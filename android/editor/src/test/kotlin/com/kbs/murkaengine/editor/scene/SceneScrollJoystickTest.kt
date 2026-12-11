package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.project.parseValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** M15.1 part S (docs/m15.1.md §7, §11): Scroll and Joystick in the scene editor's logic. */
class SceneScrollJoystickTest {
    private fun member(index: Int, scroll: Int, box: Box = Box(0.0, 0.0, 10.0, 10.0), name: String = "O$index", fixed: Boolean = false) =
        obj(index, box = box, name = name, fixed = fixed).copy(memberOf = scroll)

    private fun scroll(index: Int, members: List<Int>, box: Box = Box(0.0, 0.0, 100.0, 100.0), name: String = "S$index", fixed: Boolean = false) =
        obj(index, box = box, kind = ObjKind.Scroll, name = name, fixed = fixed, props = mapOf("objects" to members.map { "O$it" }))
            .copy(members = members)

    // ---- the scene document --------------------------------------------------------------

    @Test
    fun documentReadsMembersKindsAndOrientation() {
        val json = """
            {"status":"ok","scene":"Main","script":"main.murka",
             "design":{"w":720,"h":1280,"stretch":"expand","orientation":"auto"},
             "camera":{"present":false,"locked":false,"x":0,"y":0,"zoom":1},
             "objects":[
               {"i":0,"kind":"Scroll","base":"Scroll","name":"Shop","x":0,"y":0,"w":400,"h":600,"props":{"objects":["A"]},"members":[1]},
               {"i":1,"kind":"Square","base":"GameObject","name":"A","x":0,"y":0,"w":10,"h":10,"props":{},"memberOf":0},
               {"i":2,"kind":"Joystick","base":"Joystick","name":"Move","x":0,"y":0,"w":400,"h":400,"props":{"radius":100,"width":400,"type":"fixed"}}],
             "hidden":[],"mscnObjects":[],"classes":[],"pictures":[]}
        """.trimIndent()
        val d = SceneDoc.parse(json)
        assertEquals(listOf(ObjKind.Scroll, ObjKind.Square, ObjKind.Joystick), d.objects.map { it.kind })
        assertEquals(listOf(1), d.objects[0].members)
        assertEquals(0, d.objects[1].memberOf)
        assertNull(d.objects[2].memberOf)
        assertTrue(d.autoOrientation)
        assertFalse(d.landscape)
        assertEquals("Shop", d.scrollOf(d.objects[1])?.name)
        // Scroll and joystick areas are upright; a joystick has a radius handle.
        assertFalse(d.objects[0].canRotate)
        assertFalse(d.objects[2].canRotate)
        assertTrue(d.objects[2].canChangeRadius)
        assertTrue(d.objects[1].canRotate)
    }

    @Test
    fun anAutoGameTurnsItsFrameOthersNever() {
        val auto = SceneDoc.failed("").copy(designW = 720, designH = 1280, orientation = "auto")
        val l = auto.turned(true)
        assertEquals(1280 to 720, l.designW to l.designH)
        assertTrue(l.landscape)
        assertEquals(720 to 1280, l.turned(false).let { it.designW to it.designH })
        // Landscape numbers stored in an auto manifest turn the same way.
        val wide = auto.copy(designW = 1280, designH = 720)
        assertEquals(720 to 1280, wide.turned(false).let { it.designW to it.designH })
        val fixed = SceneDoc.failed("").copy(designW = 1280, designH = 720, orientation = "landscape")
        assertEquals(fixed, fixed.turned(false))
        assertEquals(Box(0.0, 0.0, 1280.0, 720.0), l.frame)
    }

    @Test
    fun memberProblemsFollowTheEngineRules() {
        assertEquals("scroll", obj(0, kind = ObjKind.Scroll).memberProblem)
        assertEquals("joystick", obj(0, kind = ObjKind.Joystick).memberProblem)
        assertEquals("joystick", obj(0, kind = ObjKind.Class, base = "Joystick", className = "Pad").memberProblem)
        assertEquals("body", obj(0, props = mapOf("type" to "static")).memberProblem)
        assertNull(obj(0).memberProblem)
        // A joystick's type is not a body.
        assertEquals("joystick", obj(0, kind = ObjKind.Joystick, props = mapOf("type" to "dynamic")).memberProblem)
    }

    // ---- ops -----------------------------------------------------------------------------

    @Test
    fun addJoystickIsFixedOthersAreNot() {
        // Answer 98a: "+ Add → Joystick" writes `fixed = true`.
        assertEquals(
            "{op: \"add\", kind: \"Joystick\", props: {x: 10, y: -20, fixed: true}}",
            SceneOps.add(ObjKind.Joystick, null, null, SceneOps.addValues(ObjKind.Joystick, 10.0, -20.0)),
        )
        assertEquals(
            "{op: \"add\", kind: \"Scroll\", props: {x: 0, y: 0}}",
            SceneOps.add(ObjKind.Scroll, null, null, SceneOps.addValues(ObjKind.Scroll, 0.0, 0.0)),
        )
        assertEquals(
            listOf("x" to SceneOps.num(1.0), "y" to SceneOps.num(2.0), "picture" to DataValue.Str("pictures/a.png")),
            SceneOps.addValues(ObjKind.Picture, 1.0, 2.0, "pictures/a.png"),
        )
    }

    @Test
    fun memberNamesAreWrittenAsAListOrNil() {
        val op = SceneOps.set(0, "Shop", listOf("objects" to SceneOps.names(listOf("A", "B \"x\""))))
        assertEquals("{op: \"set\", index: 0, name: \"Shop\", props: {objects: [\"A\", \"B \\\"x\\\"\"]}}", op)
        assertTrue(parseValue(op) is DataValue.MapValue)
        assertEquals(DataValue.Nil, SceneOps.names(emptyList()))
        // Choice words go as texts; Rust writes them bare.
        assertEquals(
            "{op: \"set\", index: 1, name: \"Move\", props: {type: \"following\", \"knob.size\": 40}}",
            SceneOps.set(1, "Move", listOf("type" to DataValue.Str("following"), "knob.size" to SceneOps.num(40.0))),
        )
    }

    @Test
    fun copyKeepsScrollAndJoystickValues() {
        val j = obj(
            0, kind = ObjKind.Joystick,
            props = mapOf(
                "type" to "dynamic", "deadzone" to 5L, "fixed" to true, "knob.size" to 60L, "knob.picture" to "pictures/k.png",
                "knob.color" to mapOf("r" to 255L, "g" to 0L, "b" to 0L, "a" to 70L),
            ),
        )
        val c = CopiedObject.of(j).props.toMap()
        assertEquals(DataValue.Str("dynamic"), c["type"])
        assertEquals(DataValue.Bool(true), c["fixed"])
        assertEquals(DataValue.Int(60), c["knob.size"])
        assertEquals(DataValue.Str("pictures/k.png"), c["knob.picture"])
        assertEquals(DataValue.ListValue(listOf(DataValue.Int(255), DataValue.Int(0), DataValue.Int(0), DataValue.Int(70))), c["knob.color"])
        val s = obj(1, kind = ObjKind.Scroll, props = mapOf("objects" to listOf("A", "B"), "direction" to "both", "momentum" to false))
        val sc = CopiedObject.of(s).props.toMap()
        assertEquals(DataValue.ListValue(listOf(DataValue.Str("A"), DataValue.Str("B"))), sc["objects"])
        assertEquals(DataValue.Str("both"), sc["direction"])
        assertEquals(DataValue.Bool(false), sc["momentum"])
    }

    // ---- the "Objects inside" dialog -----------------------------------------------------

    @Test
    fun memberChoicesListNamesWithReasons() {
        val shop = obj(0, kind = ObjKind.Scroll, name = "Shop", props = mapOf("objects" to listOf("Skin", "Gone")))
        val doc = SceneDoc.failed("").copy(
            objects = listOf(
                shop,
                obj(1, name = "Skin"),
                obj(2, name = "Skin"),
                obj(3, name = "Ball", props = mapOf("type" to "dynamic")),
                obj(4, kind = ObjKind.Joystick, name = "Move"),
                obj(5, kind = ObjKind.Scroll, name = "Other"),
                obj(6, name = "Shop"),
            ),
            hidden = listOf(HiddenObject(30, "inside func ready()", "Clone"), HiddenObject(31, "x", null)),
        )
        val choices = ScrollMembers.choices(doc, shop)
        assertEquals(listOf("Shop", "Skin", "Ball", "Move", "Other", "Clone", "Gone"), choices.map { it.name })
        val by = choices.associateBy { it.name }
        assertEquals("self", by["Shop"]?.problem)
        assertEquals("body", by["Ball"]?.problem)
        assertEquals("joystick", by["Move"]?.problem)
        assertEquals("scroll", by["Other"]?.problem)
        assertTrue(by["Skin"]!!.checked && by["Skin"]!!.enabled)
        assertTrue(by["Clone"]!!.enabled && !by["Clone"]!!.checked)
        // A name already in the list stays choosable, so it can be taken out.
        assertTrue(by["Gone"]!!.checked && by["Gone"]!!.enabled)
        assertFalse(by["Ball"]!!.enabled)

        // Kept names keep their order, new ones follow in the dialog's order.
        assertEquals(listOf("Gone", "Clone"), ScrollMembers.apply(listOf("Skin", "Gone"), choices, setOf("Clone", "Gone")))
        assertEquals(emptyList<String>(), ScrollMembers.apply(listOf("Skin"), choices, emptySet()))
        assertEquals(listOf("Skin", "Gone"), ScrollMembers.current(shop))
    }

    // ---- hit tests and draw order --------------------------------------------------------

    @Test
    fun membersAreDrawnWithTheirScrollAndHitOnlyInsideIt() {
        val objects = listOf(
            obj(0, box = Box(0.0, 0.0, 300.0, 300.0)),
            scroll(1, listOf(3), Box(0.0, 0.0, 100.0, 100.0)),
            obj(2, box = Box(0.0, 0.0, 20.0, 20.0)),
            member(3, 1, Box(0.0, 60.0, 40.0, 40.0)),
        )
        // The member right after its scroll, before later objects.
        assertEquals(listOf(0, 1, 3, 2), HitTest.drawOrder(objects))
        // Inside the area: the member is on top of the scroll (object 2 is above both).
        assertEquals(listOf(3, 1, 0), HitTest.hits(objects, Pt(0.0, 45.0), 0.0))
        // The member's part outside the area takes no touches.
        assertEquals(listOf(0), HitTest.hits(objects, Pt(0.0, 70.0), 0.0))
        // A fixed scroll goes on top with its members.
        val fixed = listOf(scroll(0, listOf(2), fixed = true), obj(1), member(2, 0, fixed = true))
        assertEquals(listOf(1, 0, 2), HitTest.drawOrder(fixed))
    }

    // ---- Layers ----------------------------------------------------------------------------

    private val layered = listOf(
        obj(0, name = "Bg"),
        scroll(1, listOf(2, 4)),
        member(2, 1),
        obj(3, name = "Hud"),
        member(4, 1),
        obj(5, name = "Top"),
    )

    @Test
    fun layersNestMembersUnderTheirScroll() {
        assertEquals(listOf(5, 3, 1, 0), Layers.list(layered, LayerSection.Objects))
        assertEquals(
            listOf(LayerRow(5, 0), LayerRow(3, 0), LayerRow(1, 0), LayerRow(4, 1), LayerRow(2, 1), LayerRow(0, 0)),
            Layers.rows(layered, LayerSection.Objects),
        )
        assertEquals(listOf(4, 2), Layers.peers(layered, 2))
        assertEquals(listOf(5, 3, 1, 0), Layers.peers(layered, 3))
    }

    @Test
    fun membersMoveAmongTheirScrollsMembers() {
        // Member 2 to the top of the members: after member 4's block (index 4 among all after the move).
        assertEquals(4, Layers.orderTarget(layered, 2, 0))
        assertEquals(4, Layers.step(layered, 2, forward = true))
        assertNull(Layers.step(layered, 2, forward = false))
        // Member 4 one down: before member 2.
        assertEquals(2, Layers.step(layered, 4, forward = false))
        // Top-level moves ignore the members: Hud below the scroll goes right after Bg; at its
        // own place nothing moves, though a member's block stands between it and the scroll.
        assertEquals(1, Layers.orderTarget(layered, 3, 2))
        assertEquals("{op: \"order\", index: 3, name: \"Hud\", to: 1}", Layers.orderOp(layered, 3, 2))
        assertNull(Layers.orderTarget(layered, 3, 1))
        // Top under Hud: right after the scroll's block.
        assertEquals(2, Layers.orderTarget(layered, 5, 1))
    }

    @Test
    fun dropPositionsSkipMemberRows() {
        val rows = Layers.rows(layered, LayerSection.Objects) // Top, Hud, S1, O4, O2, Bg
        // Top dropped between the scroll's members means "under the scroll": list position 2.
        assertEquals(2, Layers.dropPosition(rows, 0, 3))
        // Bg dragged to the very top.
        assertEquals(0, Layers.dropPosition(rows, 5, 0))
        // Dropped where it was: nothing moves.
        assertNull(Layers.dropPosition(rows, 1, 1))
        // A member stays among the members: O2 to the top of them.
        assertEquals(0, Layers.dropPosition(rows, 4, 3))
        assertEquals(0, Layers.dropPosition(rows, 4, 0))
        assertNull(Layers.dropPosition(rows, 3, 3))
    }

    // ---- the joystick radius handle and the scroll overlay ---------------------------------

    @Test
    fun radiusHandleFollowsScaleAndSnaps() {
        // Drawn twice as large (scale 2 or a camera zoom of 1/2): box 400 for width 200.
        val j = obj(0, box = Box(100.0, 50.0, 400.0, 400.0), kind = ObjKind.Joystick, props = mapOf("width" to 200L, "radius" to 40L))
        assertEquals(2.0, JoystickRadius.factor(j), 1e-9)
        assertEquals(Pt(180.0, 50.0), JoystickRadius.handle(j))
        assertEquals(50.0, JoystickRadius.radiusAt(j, Pt(200.0, 50.0), null), 1e-9)
        assertEquals(48.0, JoystickRadius.radiusAt(j, Pt(100.0, 50.0 + 95.0), 32.0), 1e-9)
        assertEquals(1.0, JoystickRadius.radiusAt(j, Pt(100.0, 50.0), null), 1e-9)
        assertEquals(listOf("radius" to SceneOps.num(50.0)), CanvasCommit.radius(j, 50.4))
        assertEquals(emptyList<Pair<String, DataValue>>(), CanvasCommit.radius(j, 40.2))
        assertEquals(emptyList<Pair<String, DataValue>>(), CanvasCommit.radius(j, null))
        assertFalse(obj(0, kind = ObjKind.Joystick, locked = mapOf("radius" to LockInfo(3, "code"))).canChangeRadius)
    }

    @Test
    fun contentBoundsCoverEveryMember() {
        val s = scroll(0, listOf(1, 2))
        val doc = SceneDoc.failed("").copy(
            objects = listOf(s, member(1, 0, Box(0.0, 0.0, 20.0, 20.0)), member(2, 0, Box(50.0, -200.0, 10.0, 40.0))),
        )
        assertEquals(Box(22.5, -105.0, 65.0, 230.0), contentBounds(doc, s))
        assertNull(contentBounds(doc, scroll(0, emptyList())))
    }

    @Test
    fun aScrollWithoutColorShowsTransparent() {
        assertTrue(scroll(0, emptyList()).colorIsTransparent())
        // Another object without a color line is white, not transparent.
        assertFalse(obj(1).colorIsTransparent())
        val white = mapOf("color" to mapOf("r" to 255, "g" to 255, "b" to 255))
        assertFalse(scroll(2, emptyList()).copy(props = white).colorIsTransparent())
        val clear = mapOf("color" to mapOf("r" to 255, "g" to 255, "b" to 255, "a" to 0))
        assertTrue(obj(3, props = clear).colorIsTransparent())
        // Only the scroll's own background has the transparent default.
        assertFalse(scroll(4, emptyList()).colorIsTransparent("knob.color"))
    }
}
