package com.kbs.murkaengine.editor.collision

import com.kbs.murkaengine.editor.scene.Handle
import com.kbs.murkaengine.editor.scene.Pt
import com.kbs.murkaengine.editor.scene.SceneView
import com.kbs.murkaengine.editor.ui.Route
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CollisionLogicTest {
    private fun square(size: Double = 20.0) = McolShape(
        ShapeKind.Polygon,
        points = listOf(Pt(-size, -size), Pt(size, -size), Pt(size, size), Pt(-size, size)),
    )

    private fun model(vararg shapes: McolShape) = McolModel("pictures/cat.png", 128.0, 96.0, shapes.toList())

    // ---- coordinates and snapping ---------------------------------------------------------

    @Test
    fun pictureCornersMapToFileUnits() {
        // Even size: the top-left pixel corner is (-w/2, h/2).
        assertEquals(Pt(-64.0, 48.0), McolCoords.toFile(0.0, 0.0, 128.0, 96.0))
        assertEquals(Pt(64.0, -48.0), McolCoords.toFile(128.0, 96.0, 128.0, 96.0))
        // Odd size: the center falls inside a pixel.
        assertEquals(Pt(-1.5, 1.5), McolCoords.toFile(0.0, 0.0, 3.0, 3.0))
        assertEquals(Pt(0.0, 0.0), McolCoords.toFile(1.5, 1.5, 3.0, 3.0))
        val p = Pt(12.5, -7.0)
        assertEquals(p, McolCoords.toFile(McolCoords.toPicture(p, 33.0, 17.0).x, McolCoords.toPicture(p, 33.0, 17.0).y, 33.0, 17.0))
    }

    @Test
    fun snapsToTheGridOrHalfPixels() {
        assertEquals(Pt(8.0, -16.0), McolSnap.point(Pt(9.9, -13.0), 8.0))
        assertEquals(Pt(10.0, -12.5), McolSnap.point(Pt(9.9, -12.6), null))
        assertEquals(0.5, McolSnap.size(0.1, null), 0.0)
        assertEquals(0.5, McolSnap.size(1.0, 8.0), 0.0)
        assertEquals(16.0, McolSnap.size(13.0, 8.0), 0.0)
    }

    // ---- point editing --------------------------------------------------------------------

    @Test
    fun insertingAtAGhostPutsThePointAfterTheEdgeStart() {
        val m = model(square())
        val ghosts = McolShapes.ghosts(m.shapes[0])
        assertEquals(Pt(0.0, -20.0), ghosts[0])
        assertEquals(Pt(-20.0, 0.0), ghosts[3])
        val (next, at) = McolEdit.insertPoint(m, 0, 3, Pt(-30.0, 0.0))
        assertEquals(4, at)
        assertEquals(5, next.shapes[0].points.size)
        assertEquals(Pt(-30.0, 0.0), next.shapes[0].points.last())
        val (first, at1) = McolEdit.insertPoint(m, 0, 0, Pt(0.0, -25.0))
        assertEquals(1, at1)
        assertEquals(Pt(0.0, -25.0), first.shapes[0].points[1])
    }

    @Test
    fun deletingPointsKeepsThreeAtLeast() {
        val tri = McolShape(ShapeKind.Polygon, points = listOf(Pt(0.0, 0.0), Pt(10.0, 0.0), Pt(0.0, 10.0)))
        assertNull(McolEdit.deletePoint(model(tri), 0, 1))
        val m = McolEdit.deletePoint(model(square()), 0, 2)!!
        assertEquals(listOf(Pt(-20.0, -20.0), Pt(20.0, -20.0), Pt(-20.0, 20.0)), m.shapes[0].points)
        // Unchanged models are not touched (undo keeps the old one).
        assertEquals(model(square()), McolEdit.movePoint(model(square()), 0, 9, Pt(1.0, 1.0)))
    }

    @Test
    fun shapesMoveDuplicateAndReorder() {
        val c = McolShape(ShapeKind.Circle, x = 1.0, y = 2.0, r = 3.0)
        val m = model(square(), c)
        val moved = McolEdit.moveShape(m, 1, 4.0, -4.0)
        assertEquals(McolShape(ShapeKind.Circle, x = 5.0, y = -2.0, r = 3.0), moved.shapes[1])
        val dup = McolEdit.duplicate(m, 0, 8.0)
        assertEquals(3, dup.shapes.size)
        assertEquals(Pt(-12.0, -28.0), dup.shapes[2].points[0])
        assertEquals(listOf(c, square()), McolEdit.toFront(m, 0).shapes)
        assertEquals(listOf(c, square()), McolEdit.toBack(m, 1).shapes)
        assertEquals(listOf(c), McolEdit.delete(m, 0).shapes)
    }

    @Test
    fun capsulesBecomeSixteenPoints() {
        val cap = McolShape(ShapeKind.Capsule, x = 10.0, y = 0.0, w = 60.0, h = 20.0)
        val m = McolEdit.toPolygon(model(cap), 0)
        val poly = m.shapes[0]
        assertEquals(ShapeKind.Polygon, poly.kind)
        assertEquals(16, poly.points.size)
        val b = McolShapes.bounds(poly)
        // 8 points per end: the tips are between two points (cos 12.9° of the radius).
        assertEquals(-20.0, b[0], 0.3)
        assertEquals(40.0, b[2], 0.3)
        assertEquals(-10.0, b[1], 1e-6)
        assertEquals(10.0, b[3], 1e-6)
        // A rotated (90°) capsule stands up.
        val up = McolShapes.bounds(McolEdit.toPolygon(model(cap.copy(rotation = 90.0)), 0).shapes[0])
        assertEquals(60.0, up[3] - up[1], 0.6)
        assertEquals(20.0, up[2] - up[0], 1e-6)
        // Rectangles: their 4 corners.
        val rect = McolEdit.toPolygon(model(McolShape(ShapeKind.Rect, x = 0.0, y = 0.0, w = 10.0, h = 4.0)), 0).shapes[0]
        assertEquals(4, rect.points.size)
    }

    @Test
    fun boxHandlesResizeFromTheOppositeSide() {
        val r = McolShape(ShapeKind.Rect, x = 0.0, y = 0.0, w = 20.0, h = 10.0)
        val bigger = McolEdit.resizeBox(r, Handle(1, 0), Pt(21.0, 0.0), 8.0)
        // The right edge snaps to 24 (grid 8), the left one stays at -10.
        assertEquals(34.0, bigger.w, 1e-9)
        assertEquals(7.0, bigger.x, 1e-9)
        val turned = McolEdit.rotateBox(r, Pt(10.0, 0.4), snap = true)
        assertEquals(90.0, turned.rotation, 1e-9)
        val c = McolShape(ShapeKind.Circle, x = 0.0, y = 0.0, r = 5.0)
        assertEquals(12.5, McolEdit.radius(c, Pt(12.4, 0.0), null).r, 1e-9)
    }

    @Test
    fun newShapesTakeAQuarterOfThePicture() {
        val rect = McolEdit.newShape(ShapeKind.Rect, Pt(3.0, 5.0), 128.0, 96.0, 8.0)
        assertEquals(McolShape(ShapeKind.Rect, x = 0.0, y = 8.0, w = 32.0, h = 24.0), rect)
        val circle = McolEdit.newShape(ShapeKind.Circle, Pt(0.0, 0.0), 128.0, 96.0, null)
        assertEquals(12.0, circle.r, 0.0)
    }

    @Test
    fun scalingAndTracesFollowTheSize() {
        val m = model(square(), McolShape(ShapeKind.Circle, x = 10.0, y = 10.0, r = 4.0))
        val scaled = McolEdit.scaleTo(m, 256.0, 192.0)
        assertEquals(256.0, scaled.width, 0.0)
        assertEquals(Pt(-40.0, -40.0), scaled.shapes[0].points[0])
        assertEquals(8.0, scaled.shapes[1].r, 0.0)
        val traced = McolEdit.applyTrace(m, listOf(listOf(Pt(0.0, 0.0), Pt(64.0, 0.0), Pt(0.0, 48.0))), 64.0, 48.0, replace = true)
        assertEquals(1, traced.shapes.size)
        assertEquals(Pt(128.0, 0.0), traced.shapes[0].points[1])
        assertEquals(3, McolEdit.applyTrace(m, listOf(listOf(Pt(0.0, 0.0), Pt(1.0, 0.0), Pt(0.0, 1.0))), 128.0, 96.0, replace = false).shapes.size)
    }

    @Test
    fun polygonDraftClosesOnTheFirstPoint() {
        var d = PolygonDraft()
        d = d.tap(Pt(0.0, 0.0), onFirst = false).first
        // A tap on the first point with fewer than 3 points does nothing.
        assertEquals(1, d.tap(Pt(0.0, 0.0), onFirst = true).first.points.size)
        d = d.tap(Pt(10.0, 0.0), onFirst = false).first
        assertFalse(d.canFinish)
        d = d.tap(Pt(10.0, 10.0), onFirst = false).first
        assertTrue(d.canFinish)
        // The same point twice in a row is one point.
        assertEquals(3, d.tap(Pt(10.0, 10.0), onFirst = false).first.points.size)
        val (closed, done) = d.tap(Pt(0.0, 0.0), onFirst = true)
        assertTrue(done)
        assertEquals(3, closed.shape().points.size)
        assertEquals(2, d.undo().points.size)
    }

    // ---- hit tests ------------------------------------------------------------------------

    private val view = SceneView(0.0, 0.0, 2.0)
    private val w = 400.0
    private val h = 300.0

    private fun screen(p: Pt) = view.toScreen(w, h, p)

    @Test
    fun pointsOfTheSelectedShapeComeFirst() {
        val a = square(20.0)
        val b = McolShape(ShapeKind.Polygon, points = listOf(Pt(22.0, 22.0), Pt(60.0, 22.0), Pt(60.0, 60.0)))
        val m = model(a, b)
        // (20, 20) of shape 0 and (22, 22) of shape 1 lie close; the selection wins.
        val t0 = McolHit.target(m, CollisionSelection(0), view, w, h, screen(Pt(21.0, 21.0)), 1.0)
        assertEquals(McolTarget.Point(0, 2), t0)
        val t1 = McolHit.target(m, CollisionSelection(1), view, w, h, screen(Pt(21.0, 21.0)), 1.0)
        assertEquals(McolTarget.Point(1, 0), t1)
        // Without a selection the nearest point wins.
        assertEquals(McolTarget.Point(1, 0), McolHit.target(m, null, view, w, h, screen(Pt(22.0, 22.0)), 1.0))
    }

    @Test
    fun ghostsInsidesAndEmpty() {
        val m = model(square(20.0))
        assertEquals(McolTarget.Ghost(0, 0), McolHit.target(m, CollisionSelection(0), view, w, h, screen(Pt(0.0, -20.0)), 1.0))
        // No ghosts without a selection: the edge middle is inside the shape's touch area.
        assertEquals(McolTarget.Inside(0), McolHit.target(m, null, view, w, h, screen(Pt(0.0, 0.0)), 1.0))
        assertEquals(McolTarget.Empty, McolHit.target(m, null, view, w, h, screen(Pt(90.0, 70.0)), 1.0))
    }

    @Test
    fun boxHandlesAndRadius() {
        val r = McolShape(ShapeKind.Rect, x = 0.0, y = 0.0, w = 80.0, h = 60.0)
        val t = McolHit.target(model(r), CollisionSelection(0), view, w, h, screen(Pt(40.0, 30.0)), 1.0)
        assertTrue(t is McolTarget.BoxHandle && t.handle == Handle(1, 1))
        val c = McolShape(ShapeKind.Circle, x = 0.0, y = 0.0, r = 30.0)
        assertTrue(McolHit.target(model(c), CollisionSelection(0), view, w, h, screen(Pt(30.0, 0.0)), 1.0) is McolTarget.Radius)
        // Deep inside: the shape moves.
        assertEquals(McolTarget.Inside(0), McolHit.target(model(c), CollisionSelection(0), view, w, h, screen(Pt(0.0, 0.0)), 1.0))
    }

    @Test
    fun aSecondTapCyclesThroughOverlappingShapes() {
        val m = model(square(20.0), square(10.0))
        assertEquals(1, McolHit.pick(m, Pt(0.0, 0.0), null, again = false))
        assertEquals(0, McolHit.pick(m, Pt(0.0, 0.0), 1, again = true))
        assertEquals(1, McolHit.pick(m, Pt(0.0, 0.0), 0, again = true))
        assertNull(McolHit.pick(m, Pt(50.0, 0.0), 0, again = true))
    }

    // ---- files ----------------------------------------------------------------------------

    @Test
    fun newFilesAreNamedAfterThePicture() {
        assertEquals(NewCollisionTarget.Create("collisions/cat.mcol"), CollisionFiles.target("pictures/cat.png", emptyMap()))
        val same = mapOf("collisions/cat.mcol" to "pictures/cat.png")
        assertEquals(NewCollisionTarget.Open("collisions/cat.mcol"), CollisionFiles.target("pictures/cat.png", same))
        val other = mapOf("collisions/Cat.mcol" to "pictures/a/cat.png", "collisions/cat_2.mcol" to null)
        assertEquals(NewCollisionTarget.Create("collisions/cat_3.mcol"), CollisionFiles.target("pictures/b/cat.png", other))
        assertEquals(
            NewCollisionTarget.Create("collisions/collision2.mcol"),
            CollisionFiles.target(null, mapOf("collisions/collision1.mcol" to null, "collisions/collision3.mcol" to null)),
        )
        assertEquals("collision", CollisionFiles.baseName("pictures/.png"))
        assertEquals("collisions/hero.mcol", CollisionFiles.pathForName(" hero "))
        assertEquals("collisions/hero.mcol", CollisionFiles.pathForName("hero.MCOL".lowercase()))
        assertNull(CollisionFiles.pathForName("a/b"))
        assertNull(CollisionFiles.pathForName(""))
    }

    @Test
    fun readsThePictureLine() {
        assertEquals("pictures/cat.png", CollisionFiles.pictureOf("mcol 1\n\npicture = res(\"pictures/cat.png\")\nsize = [1, 1]\n"))
        assertNull(CollisionFiles.pictureOf("mcol 1\nsize = [1, 1]\n"))
    }

    // ---- undo -----------------------------------------------------------------------------

    @Test
    fun snapshotUndoKeepsAHundredSteps() {
        val u = SnapshotUndo<Int>(limit = 3)
        for (i in 0..4) u.push(i)
        assertEquals(4, u.undo(5))
        assertEquals(3, u.undo(4))
        assertEquals(2, u.undo(3))
        assertNull(u.undo(2))
        assertEquals(3, u.redo(2))
        // A new edit drops redo.
        u.push(3)
        assertFalse(u.canRedo)
        // A failed undo is put back.
        val taken = u.undo(9)!!
        u.restore(taken, wasUndo = true)
        assertTrue(u.canUndo)
        assertFalse(u.canRedo)
        assertEquals(taken, u.undo(9))
    }

    // ---- text and JSON --------------------------------------------------------------------

    @Test
    fun modelText() {
        val m = McolModel(
            "pictures/cat.png", 128.0, 96.0,
            listOf(
                square(20.0),
                McolShape(ShapeKind.Rect, x = 0.0, y = 30.5, w = 40.0, h = 16.0, rotation = 15.0, extra = "sensor: true"),
                McolShape(ShapeKind.Circle, x = 0.0, y = 30.0, r = 12.25),
            ),
            extra = "note = 1\n",
        )
        assertEquals(
            "mcol 1\npicture = res(\"pictures/cat.png\")\nsize = [128, 96]\nnote = 1\nshapes = [\n" +
                "    {polygon: [[-20, -20], [20, -20], [20, 20], [-20, 20]]},\n" +
                "    {rect: [0, 30.5, 40, 16], rotation: 15, sensor: true},\n" +
                "    {circle: [0, 30, 12.25]},\n" +
                "]\n",
            m.toText(),
        )
        assertEquals("0.33", McolNumbers.format(1.0 / 3))
        assertEquals("-2", McolNumbers.format(-2.0))
        assertEquals("0", McolNumbers.format(-0.001))
    }

    @Test
    fun readsTheDocumentJson() {
        val json = """{"status":"ok","picture":"pictures/cat.png","pictureFound":true,"pictureSize":[128,96],
            "size":[128,96],"canonical":false,
            "shapes":[{"kind":"polygon","points":[[-40,-48],[40,-48],[52,10]]},{"kind":"rect","x":0,"y":30,"w":40,"h":16,"rotation":0,"extra":"sensor: true"},
                      {"kind":"capsule","x":-20,"y":0,"w":60,"h":20,"rotation":90}],
            "extra":"",
            "pieces":[{"shape":0,"polygon":[[0,0],[1,0],[0,1]]},{"shape":2,"capsule":[[-20,-20],[-20,20],10]}],
            "pieceCount":2,
            "problems":[{"shape":0,"point":2,"at":[52,10],"error":true,"message":"crosses","hints":["drag it"]}],
            "warnings":[]}"""
        val r = McolJson.read(json) as McolRead.Ok
        assertEquals(3, r.model.shapes.size)
        assertEquals(ShapeKind.Capsule, r.model.shapes[2].kind)
        assertEquals("sensor: true", r.model.shapes[1].extra)
        assertEquals(128 to 96, r.pictureSize)
        assertFalse(r.canonical)
        assertEquals(1, r.analysis.errors)
        assertEquals(Pt(52.0, 10.0), r.analysis.problems[0].at)
        assertEquals(10.0, r.analysis.pieces[1].capsule!!.third, 0.0)
        val e = McolJson.read("""{"status":"parseError","error":{"line":3,"col":1,"message":"bad","hints":["x"]}}""")
        assertEquals(McolRead.ParseError(3, 1, "bad", listOf("x")), e)
        assertEquals(McolWrite.Refused("no", emptyList()), McolJson.write("""{"ok":false,"message":"no"}"""))
        val t = McolJson.trace("""{"outlines":[[[0,0],[1,0],[0,1]],[[0,0]]],"points":3,"pieceCount":1,"size":[64,48]}""")!!
        assertEquals(1, t.outlines.size)
        assertEquals(64.0, t.width, 0.0)
    }

    @Test
    fun collisionRoutesSurviveColons() {
        val r = Route.CollisionEditor("folder:content://x/y", "collisions/a:b.mcol")
        assertEquals(r, Route.decode(Route.encode(r)))
        assertNull(Route.decode("collision:99:short"))
    }
}
