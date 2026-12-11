package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.project.parseValue
import com.kbs.murkaengine.editor.project.quote
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SceneEditLogicTest {
    // ---- op writer ------------------------------------------------------------------------

    @Test
    fun opKeysThatAreKeywordsAreQuoted() {
        val op = SceneOps.add(ObjKind.Class, "Player", null, listOf("x" to SceneOps.num(10.0), "y" to SceneOps.num(-2.5)))
        assertEquals("{op: \"add\", kind: \"Class\", \"class\": \"Player\", props: {x: 10, y: -2.5}}", op)
        assertEquals(
            "{op: \"set\", index: 3, name: \"Hero\", props: {\"end\": 1}}",
            SceneOps.set(3, "Hero", listOf("end" to DataValue.Int(1))),
        )
    }

    @Test
    fun textsAreEscapedAndReadBack() {
        val nasty = "a \"quoted\" line\nnext\t\\ end}{ 😀"
        val op = SceneOps.set(0, "T", listOf("text" to SceneOps.str(nasty)))
        assertTrue(op.contains("text: " + quote(nasty)))
        val back = parseValue(op) as DataValue.MapValue
        val props = back.entries.first { it.first == "props" }.second as DataValue.MapValue
        assertEquals(DataValue.Str(nasty), props.entries.single().second)
    }

    @Test
    fun everyOperationParsesBack() {
        val copied = CopiedObject(
            ObjKind.Class, "Enemy", "Bad", listOf("color" to SceneOps.color(SceneColor(255.0, 0.0, 10.4, 50.0), true)), listOf("text"),
        )
        val ops = listOf(
            SceneOps.paste(copied, 32.0, -64.0),
            SceneOps.delete(1, "A"),
            SceneOps.order(1, "A", 0),
            SceneOps.rename(2, "A", "B", group = true, check = false),
            SceneOps.camera(listOf("zoom" to SceneOps.num(1.25))),
            SceneOps.cameraDelete(),
        )
        for (op in ops) assertTrue(op, parseValue(op) is DataValue.MapValue)
        assertEquals(
            "{op: \"paste\", object: {kind: \"Class\", \"class\": \"Enemy\", name: \"Bad\", props: {color: [255, 0, 10, 50]}, " +
                "locked: [\"text\"]}, x: 32, y: -64}",
            ops[0],
        )
        assertEquals("{op: \"rename\", index: 2, name: \"A\", newName: \"B\", scope: \"group\", check: false}", ops[3])
        assertEquals(DataValue.Int(2), SceneOps.num(2.0))
        assertEquals(DataValue.Float(2.5), SceneOps.num(2.5))
    }

    @Test
    fun copyTakesOnlyOwnLiteralValues() {
        val o = obj(
            0, kind = ObjKind.Text,
            props = mapOf(
                "x" to 5L, "text" to "Hi", "scale" to 1.5, "color" to mapOf("r" to 1L, "g" to 2L, "b" to 3L, "a" to 40L),
                "visible" to false, "rotation" to 15L,
            ),
            locked = mapOf("text" to LockInfo(7, "code"), "rotation" to LockInfo(2, "group")),
        )
        val c = CopiedObject.of(o)
        assertEquals(listOf("text"), c.locked)
        val keys = c.props.map { it.first }
        assertFalse("x" in keys || "text" in keys || "rotation" in keys)
        assertEquals(DataValue.Float(1.5), c.props.first { it.first == "scale" }.second)
        assertEquals(DataValue.Bool(false), c.props.first { it.first == "visible" }.second)
        assertEquals(
            DataValue.ListValue(listOf(DataValue.Int(1), DataValue.Int(2), DataValue.Int(3), DataValue.Int(40))),
            c.props.first { it.first == "color" }.second,
        )
    }

    @Test
    fun copyTakesFlipXFixedAndType() {
        val o = obj(
            0, kind = ObjKind.Picture,
            props = mapOf(
                "picture" to "pictures/cat.png", "flipX" to true, "fixed" to true, "type" to "dynamic",
                "sensor" to true, "alpha" to 50L, "width" to 10L, "height" to 20L,
            ),
        )
        val c = CopiedObject.of(o)
        assertEquals(DataValue.Bool(true), c.props.first { it.first == "flipX" }.second)
        assertEquals(DataValue.Bool(true), c.props.first { it.first == "fixed" }.second)
        assertEquals(DataValue.Str("dynamic"), c.props.first { it.first == "type" }.second)
        assertEquals(DataValue.Bool(true), c.props.first { it.first == "sensor" }.second)
    }

    @Test
    fun nameChecks() {
        assertTrue(SceneNames.isValid("Player2") && SceneNames.isValid("_x"))
        assertFalse(SceneNames.isValid("class") || SceneNames.isValid("2x") || SceneNames.isValid("a b") || SceneNames.isValid(""))
        assertTrue(SceneNames.isSceneName("Level_1"))
        assertFalse(SceneNames.isSceneName("Level-1") || SceneNames.isSceneName("a:b"))
    }

    // ---- text changes and undo ----------------------------------------------------------

    @Test
    fun diffIsMinimalAndNeverSplitsSurrogates() {
        val c = TextDiff.replace("f", "x = 10\ny = 2\n", "x = 15\ny = 2\n")!!
        assertEquals(FileChange("f", 5, "0", "5"), c)
        assertNull(TextDiff.replace("f", "same", "same"))
        // Same high surrogate, different low one: the whole emoji is replaced.
        val e = TextDiff.replace("f", "x😀y", "x😃y")!!
        assertEquals("😀", e.removed)
        assertEquals("😃", e.inserted)
        // Same low surrogate, different high one.
        val l = TextDiff.replace("f", "😀", "🈀")!!
        assertEquals(0, l.offset)
        assertEquals(2, l.removed.length)
        for ((a, b) in listOf("" to "abc", "abc" to "", "abcabc" to "abc", "aXa" to "aYYa", "😀😀" to "😀")) {
            val d = TextDiff.replace("f", a, b)!!
            assertEquals(b, TextDiff.apply(a, d))
            assertEquals(a, TextDiff.apply(b, d.inverse()))
        }
    }

    /** Open documents: texts and versions, like the workspace session. */
    private class Docs(vararg files: Pair<String, String>) : TextTarget {
        val texts = HashMap(files.toMap())
        val versions = HashMap(files.associate { it.first to 1L })

        override fun version(path: String) = versions[path]

        override fun apply(change: FileChange): Long {
            texts[change.path] = TextDiff.apply(texts.getValue(change.path), change)
            versions[change.path] = versions.getValue(change.path) + 1
            return versions.getValue(change.path)
        }

        /** A scene edit: new texts, applied and pushed like SceneEditorState.edit. */
        fun edit(stack: SceneUndoStack, new: Map<String, String>, before: Selection?, after: Selection?) {
            val from = HashMap(versions)
            val changes = new.mapNotNull { (p, t) -> TextDiff.replace(p, texts.getValue(p), t) }
            val v = HashMap<String, Long>()
            for (c in changes) v[c.path] = apply(c)
            stack.push(UndoEntry(changes, v, before, after), from)
        }
    }

    @Test
    fun undoAndRedoAcrossSeveralFiles() {
        val docs = Docs("main.murka" to "A.x = 1\n", "other.murka" to "print(A)\n")
        val stack = SceneUndoStack()
        assertEquals(SceneUndoStack.Result.Empty, stack.undo(docs))
        docs.edit(stack, mapOf("main.murka" to "A.x = 2\n"), Selection.Object(0), Selection.Object(0))
        // A rename touches two files in one step.
        docs.edit(stack, mapOf("main.murka" to "B.x = 2\n", "other.murka" to "print(B)\n"), Selection.Object(0), Selection.Camera)
        assertEquals(SceneUndoStack.Result.Done(Selection.Object(0)), stack.undo(docs))
        assertEquals("A.x = 2\n", docs.texts["main.murka"])
        assertEquals("print(A)\n", docs.texts["other.murka"])
        assertEquals(SceneUndoStack.Result.Done(Selection.Camera), stack.redo(docs))
        assertEquals("print(B)\n", docs.texts["other.murka"])
        stack.undo(docs)
        stack.undo(docs)
        assertEquals("A.x = 1\n", docs.texts["main.murka"])
        assertFalse(stack.canUndo)
        assertTrue(stack.canRedo)
        // A new edit drops the redo branch.
        docs.edit(stack, mapOf("main.murka" to "A.x = 9\n"), null, null)
        assertFalse(stack.canRedo)
    }

    @Test
    fun aChangeInTheCodeEditorMakesTheStackStale() {
        val docs = Docs("main.murka" to "A.x = 1\n")
        val stack = SceneUndoStack()
        docs.edit(stack, mapOf("main.murka" to "A.x = 2\n"), null, null)
        // Typed in the code editor: the version moves on.
        docs.apply(FileChange("main.murka", 0, "", "# hi\n"))
        assertEquals(SceneUndoStack.Result.Stale, stack.undo(docs))
        assertFalse(stack.canUndo || stack.canRedo)
        assertEquals("# hi\nA.x = 2\n", docs.texts["main.murka"])
    }

    @Test
    fun aCodeChangeBetweenTwoEditsDropsTheOlderOnes() {
        val docs = Docs("main.murka" to "A.x = 1\n")
        val stack = SceneUndoStack()
        docs.edit(stack, mapOf("main.murka" to "A.x = 2\n"), null, null)
        docs.apply(FileChange("main.murka", 0, "", "# hi\n"))
        docs.edit(stack, mapOf("main.murka" to "# hi\nA.x = 3\n"), null, null)
        assertTrue(stack.undo(docs) is SceneUndoStack.Result.Done)
        // The first edit's offsets would be off by the typed line: it was dropped.
        assertFalse(stack.canUndo)
        assertEquals("# hi\nA.x = 2\n", docs.texts["main.murka"])
    }

    @Test
    fun anUnrelatedFileChangedElsewhereStopsOnlyTheEntriesThatTouchIt() {
        val docs = Docs("a" to "1", "b" to "1")
        val stack = SceneUndoStack()
        docs.edit(stack, mapOf("b" to "2"), null, null)
        docs.edit(stack, mapOf("a" to "2"), null, null)
        docs.apply(FileChange("b", 0, "", "x"))
        assertTrue(stack.undo(docs) is SceneUndoStack.Result.Done)
        assertEquals(SceneUndoStack.Result.Stale, stack.undo(docs))
        assertEquals("x2", docs.texts["b"])
    }

    @Test
    fun theStackIsBounded() {
        val docs = Docs("f" to "0")
        val stack = SceneUndoStack(max = 3)
        for (i in 1..5) docs.edit(stack, mapOf("f" to "$i"), null, null)
        repeat(3) { assertTrue(stack.undo(docs) is SceneUndoStack.Result.Done) }
        assertEquals(SceneUndoStack.Result.Empty, stack.undo(docs))
        assertEquals("2", docs.texts["f"])
    }

    @Test
    fun editsApplyOnlyToTheVersionsTheyWereMadeFrom() {
        val now = mapOf("main.murka" to 4L, "other.murka" to 2L)
        assertTrue(EditVersions.applicable(mapOf("main.murka" to 4L), setOf("main.murka")) { now[it] })
        // One file of the edit moved on: nothing is applied.
        assertFalse(EditVersions.applicable(mapOf("main.murka" to 4L, "other.murka" to 1L), setOf("main.murka", "other.murka")) { now[it] })
        // A file the edit did not read only has to be open.
        assertTrue(EditVersions.applicable(mapOf("main.murka" to 4L), setOf("main.murka", "other.murka")) { now[it] })
        assertFalse(EditVersions.applicable(emptyMap(), setOf("closed.murka")) { now[it] })
    }

    // ---- Layers -------------------------------------------------------------------------

    @Test
    fun layersMapListPositionsToFileIndexes() {
        val objects = (0..3).map { obj(it) }
        assertEquals(listOf(3, 2, 1, 0), Layers.list(objects, LayerSection.Objects))
        // Bottom to top: after the last object.
        assertEquals(3, Layers.orderTarget(objects, 0, 0))
        // Top to bottom: before the first.
        assertEquals(0, Layers.orderTarget(objects, 3, 3))
        // Its own place: nothing to do.
        assertNull(Layers.orderTarget(objects, 1, 2))
        assertEquals(2, Layers.step(objects, 1, forward = true))
        assertEquals(0, Layers.step(objects, 1, forward = false))
        assertNull(Layers.step(objects, 3, forward = true))
        assertNull(Layers.step(objects, 0, forward = false))
    }

    @Test
    fun layersKeepFixedObjectsInTheirOwnSection() {
        val objects = listOf(obj(0, fixed = true), obj(1), obj(2, fixed = true), obj(3))
        assertEquals(listOf(2, 0), Layers.list(objects, LayerSection.Fixed))
        assertEquals(listOf(3, 1), Layers.list(objects, LayerSection.Objects))
        // To the top of the fixed list: right after object 2 in the file.
        assertEquals(2, Layers.orderTarget(objects, 0, 0))
        assertEquals(3, Layers.orderTarget(objects, 1, 0))
        assertNull(Layers.orderTarget(listOf(obj(0), obj(1, fixed = true)), 0, 0))
    }

    @Test
    fun layersSecondMoveNamesTheObjectNowAtTheIndex() {
        // Bug (M15.1): after one move the section's index list is the same ([1, 0]) while the
        // names swapped places, so a drop handled with the document of the first move sent
        // `index: 1, name: "Square1"` for Circle1's row and Rust refused it as stale ("The code
        // changed; try again"). The op must come from the document as it is at the drop.
        val first = listOf(obj(0, name = "Square1"), obj(1, name = "Circle1"))
        assertEquals(SceneOps.order(1, "Circle1", 0), Layers.orderOp(first, 1, 1))
        val afterMove = listOf(obj(0, name = "Circle1"), obj(1, name = "Square1"))
        assertEquals(Layers.list(first, LayerSection.Objects), Layers.list(afterMove, LayerSection.Objects))
        // Dragging the top row (index 1) down again: the op names Square1, not Circle1.
        assertEquals(SceneOps.order(1, "Square1", 0), Layers.orderOp(afterMove, 1, 1))
        // Nothing moves: no op.
        assertNull(Layers.orderOp(afterMove, 1, 0))
        assertNull(Layers.orderOp(afterMove, 7, 0))
    }

    // ---- canvas commits -----------------------------------------------------------------

    private val noCamera = CameraInfo(false, false, 0.0, 0.0, 1.0, null)

    @Test
    fun moveWritesWholePixelsAndOnlyChangedValues() {
        val o = obj(0, props = mapOf("x" to 10L, "y" to 20L))
        assertEquals(listOf("x" to SceneOps.num(13.0)), CanvasCommit.move(o, Box(12.6, 19.8, 10.0, 10.0), noCamera))
        assertEquals(emptyList<Pair<String, DataValue>>(), CanvasCommit.move(o, Box(10.2, 20.0, 10.0, 10.0), noCamera))
        // A fixed object is written relative to the camera (and its zoom).
        val cam = CameraInfo(true, false, 100.0, 0.0, 2.0, 3)
        val f = obj(1, fixed = true, props = mapOf("x" to 20L, "y" to 20L))
        assertEquals(Pt(20.0, 20.0), CanvasCommit.codePosition(f, Pt(110.0, 10.0), cam))
        assertTrue(CanvasCommit.move(f, Box(110.0, 10.0, 1.0, 1.0), cam).isEmpty())
    }

    @Test
    fun resizeWritesCodeValues() {
        val sq = obj(0, props = mapOf("width" to 100L, "height" to 50L))
        val r = CanvasCommit.resize(sq, Box(0.0, 0.0, 100.0, 50.0), Box(0.0, 0.0, 200.0, 50.0), noCamera)
        assertEquals(listOf("width" to SceneOps.num(200.0), "height" to SceneOps.num(50.0)), r)
        val c = obj(1, kind = ObjKind.Circle, props = mapOf("radius" to 10L))
        assertEquals(
            listOf("radius" to SceneOps.num(20.0)),
            CanvasCommit.resize(c, Box(0.0, 0.0, 20.0, 20.0, circle = true), Box(0.0, 0.0, 40.0, 40.0, circle = true), noCamera),
        )
        val t = obj(2, kind = ObjKind.Text, props = mapOf("scale" to 1.5))
        assertEquals(
            listOf("scale" to SceneOps.num(2.25)),
            CanvasCommit.resize(t, Box(0.0, 0.0, 60.0, 20.0), Box(0.0, 0.0, 90.0, 30.0), noCamera),
        )
        // Moved while resized: the position is written too.
        val moved = CanvasCommit.resize(sq, Box(0.0, 0.0, 100.0, 50.0), Box(50.0, 0.0, 200.0, 50.0), noCamera)
        assertEquals(SceneOps.num(50.0), moved.first { it.first == "x" }.second)
    }

    @Test
    fun rotationAndCamera() {
        val o = obj(0, props = mapOf("rotation" to 0L))
        assertTrue(CanvasCommit.rotate(o, Box(0.0, 0.0, 1.0, 1.0, rotation = 359.6)).isEmpty())
        assertEquals(listOf("rotation" to SceneOps.num(-90.0)), CanvasCommit.rotate(o, Box(0.0, 0.0, 1.0, 1.0, rotation = 270.0)))
        val cam = CameraInfo(true, false, 0.0, 0.0, 1.0, 2)
        assertEquals(2.0, CanvasCommit.cameraZoom(cam, Box(0.0, 0.0, 1280.0, 720.0), Box(0.0, 0.0, 640.0, 360.0), true), 1e-9)
        assertEquals(listOf("y" to SceneOps.num(-40.0)), CanvasCommit.cameraMove(cam, Box(0.2, -40.0, 1280.0, 720.0)))
    }

    // ---- engine answers -----------------------------------------------------------------

    @Test
    fun sceneDocumentParses() {
        val json = """
            {"status":"ok","scene":"Main","script":"main.murka","design":{"w":800,"h":600},
             "camera":{"present":true,"locked":false,"x":10,"y":0,"zoom":2,"line":4},
             "objects":[{"i":0,"kind":"Class","class":"Player","base":"GameObject","name":"P","line":7,
               "firstLine":7,"lastLine":9,"x":1,"y":2,"w":30,"h":40,"rotation":15,"fixed":false,
               "group":2,"groupFirst":false,"props":{"x":1,"text":"hi \"there\"","color":{"r":255,"g":0,"b":0}},
               "locked":{"x":{"line":7,"reason":"group"}},"warnings":["no picture"]}],
             "hidden":[{"line":12,"reason":"in a loop"}],"mscnObjects":[{"name":"Wall","x":0,"y":0}],
             "classes":[{"name":"Player","base":"GameObject","file":"player.murka","initParams":[]}],
             "pictures":["cat.png"]}
        """.trimIndent()
        val d = SceneDoc.parse(json)
        assertEquals(SceneStatus.Ok, d.status)
        assertEquals(Box(10.0, 0.0, 400.0, 300.0), d.frame)
        val o = d.objects.single()
        assertEquals(ObjKind.Class, o.kind)
        assertEquals("Player", o.className)
        assertTrue(o.laterMember)
        assertFalse(o.canMove)
        assertEquals("hi \"there\"", o.text("text"))
        assertEquals(SceneColor(255.0, 0.0, 0.0), o.color())
        assertEquals(listOf("no picture"), o.warnings)
        assertNull(d.hidden.single().name)
        assertEquals(listOf("cat.png"), d.pictures)

        val err = SceneDoc.parse("""{"status":"parseError","error":{"file":"main.murka","line":3,"col":5,"message":"bad","hints":["h"]}}""")
        assertEquals(SceneStatus.ParseError, err.status)
        assertEquals(SceneError("main.murka", 3, 5, "bad", listOf("h")), err.error)
        assertEquals(SceneStatus.Failed, SceneDoc.parse("not json").status)
        assertEquals("boom", SceneDoc.parse("""{"ok":false,"message":"boom"}""").error?.message)
    }

    @Test
    fun editAnswersParse() {
        assertEquals(
            EditAnswer.Texts(mapOf("main.murka" to "x\n"), 2, "renamed"),
            EditAnswer.parse("""{"ok":true,"files":{"main.murka":"x\n"},"focus":2,"note":"renamed"}"""),
        )
        assertEquals(
            EditAnswer.RenameCheck(listOf(Place("a.murka", 3, "A.x = 1", null)), listOf(Place("b.murka", 1, "\"A\"", "a text"))),
            EditAnswer.parse(
                """{"ok":true,"changed":[{"file":"a.murka","line":3,"text":"A.x = 1"}],
                   "unchanged":[{"file":"b.murka","line":1,"text":"\"A\"","why":"a text"}]}""",
            ),
        )
        assertEquals(EditAnswer.Refused("no", listOf("try"), 4), EditAnswer.parse("""{"ok":false,"message":"no","hints":["try"],"line":4}"""))
        assertTrue(EditAnswer.parse("{") is EditAnswer.Refused)
        assertEquals(listOf(Place("m", 1, "A", null)), EditAnswer.parseUses("""{"ok":true,"uses":[{"file":"m","line":1,"text":"A"}]}"""))
        assertNull(EditAnswer.parseUses("""{"ok":false}"""))
    }

    @Test
    fun colors() {
        assertEquals(SceneColor(255.0, 136.0, 0.0), SceneColor.parseHex("#f80"))
        assertEquals(SceneColor(18.0, 52.0, 86.0), SceneColor.parseHex("123456"))
        assertNull(SceneColor.parseHex("#12345"))
        assertNull(SceneColor.parseHex("zzz"))
        assertEquals("#ff0a00", SceneColor(300.0, 10.4, -5.0).hex)
    }
}
