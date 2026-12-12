package com.kbs.murkaengine.editor.scene

import com.kbs.murkaengine.editor.project.DataValue
import com.kbs.murkaengine.editor.project.parseValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** M15.1 part T: odd input for the scene editor's Scroll, Layers and member logic. */
class M151TesterSceneTest {
    private fun scroll(index: Int, members: List<Int>, name: String = "S$index", fixed: Boolean = false) =
        obj(index, kind = ObjKind.Scroll, name = name, fixed = fixed, props = mapOf("objects" to members.map { "O$it" }))
            .copy(members = members)

    private fun member(index: Int, scroll: Int, fixed: Boolean = false) =
        obj(index, fixed = fixed).copy(memberOf = scroll)

    // ---- Layers --------------------------------------------------------------------------

    @Test
    fun aMemberWhoseScrollIsGoneIsAnOrdinaryObject() {
        // memberOf points at an index that is not in the document (stale JSON, a deleted scroll).
        val objects = listOf(obj(0), member(1, scroll = 7), obj(2))
        assertEquals(listOf(2, 1, 0), Layers.list(objects, LayerSection.Objects))
        assertEquals(listOf(0, 0, 0), Layers.rows(objects, LayerSection.Objects).map { it.depth })
        assertEquals(listOf(2, 1, 0), Layers.peers(objects, 1))
    }

    @Test
    fun aFixedScrollKeepsItsMembersInTheFixedSection() {
        // The engine reports a member's fixed as its scroll's (docs/m15.1.md §11).
        val objects = listOf(scroll(0, listOf(1, 2), fixed = true), member(1, 0, fixed = true), member(2, 0, fixed = true), obj(3))
        assertEquals(listOf(0), Layers.list(objects, LayerSection.Fixed))
        assertEquals(listOf(3), Layers.list(objects, LayerSection.Objects))
        assertEquals(listOf(0 to 0, 2 to 1, 1 to 1), Layers.rows(objects, LayerSection.Fixed).map { it.index to it.depth })
    }

    @Test
    fun aScrollWithOneMemberOrNoneHasNothingToReorderInside() {
        val one = listOf(scroll(0, listOf(1)), member(1, 0))
        assertNull(Layers.orderTarget(one, 1, 0))
        assertNull(Layers.step(one, 1, forward = true))
        assertNull(Layers.step(one, 1, forward = false))
        assertNull(Layers.orderOp(one, 1, 0))
        val none = listOf(scroll(0, emptyList()))
        assertEquals(listOf(LayerRow(0, 0)), Layers.rows(none, LayerSection.Objects).map { LayerRow(it.index, it.depth) })
        // An index that does not exist.
        assertNull(Layers.orderTarget(one, 42, 0))
        assertNull(Layers.step(one, 42, forward = true))
        assertNull(Layers.orderOp(one, 42, 0))
    }

    @Test
    fun dropPositionsSurviveOutOfRangeInput() {
        val rows = listOf(LayerRow(0, 0), LayerRow(1, 1), LayerRow(2, 1), LayerRow(3, 0))
        assertNull(Layers.dropPosition(emptyList(), 0, 0))
        assertNull(Layers.dropPosition(rows, -1, 0))
        assertNull(Layers.dropPosition(rows, 9, 0))
        // A target far past either end is clamped, not a crash.
        assertEquals(1, Layers.dropPosition(rows, 0, 99))
        assertNull(Layers.dropPosition(rows, 0, -99))
        assertEquals(1, Layers.dropPosition(rows, 1, 99))
        assertNull(Layers.dropPosition(rows, 1, -99).takeIf { false })
    }

    // ---- the "Objects inside" dialog -------------------------------------------------------

    @Test
    fun applyKeepsOrderDropsDuplicatesAndIgnoresStaleNames() {
        val choices = listOf(MemberChoice("A", true, null), MemberChoice("B", false, null), MemberChoice("C", false, null))
        // Duplicates in the written list collapse; a name nobody offers is dropped unless selected.
        assertEquals(listOf("A", "C"), ScrollMembers.apply(listOf("A", "A", "Gone"), choices, setOf("A", "C")))
        assertEquals(listOf("A", "Gone"), ScrollMembers.apply(listOf("A", "Gone"), choices, setOf("A", "Gone")))
        assertEquals(emptyList<String>(), ScrollMembers.apply(listOf("A"), choices, emptySet()))
        assertEquals(listOf("B", "C"), ScrollMembers.apply(emptyList(), choices, setOf("C", "B")))
        // A selected name the dialog never showed is not invented.
        assertEquals(listOf("A"), ScrollMembers.apply(listOf("A"), choices, setOf("A", "Phantom")))
    }

    @Test
    fun aMemberListThatIsCodeOrWrongTypedReadsAsEmpty() {
        assertEquals(emptyList<String>(), ScrollMembers.current(obj(0, kind = ObjKind.Scroll)))
        assertEquals(emptyList<String>(), ScrollMembers.current(obj(0, kind = ObjKind.Scroll, props = mapOf("objects" to null))))
        assertEquals(emptyList<String>(), ScrollMembers.current(obj(0, kind = ObjKind.Scroll, props = mapOf("objects" to "A"))))
        assertEquals(listOf("A"), ScrollMembers.current(obj(0, kind = ObjKind.Scroll, props = mapOf("objects" to listOf("A", 5L, null)))))
    }

    @Test
    fun choicesNeverOfferAHiddenObjectWithoutAName() {
        val shop = scroll(0, emptyList(), name = "Shop")
        val doc = SceneDoc.failed("").copy(
            objects = listOf(shop),
            hidden = listOf(HiddenObject(5, "in a loop", null), HiddenObject(6, "in a loop", "Clone"), HiddenObject(7, "again", "Clone")),
        )
        val names = ScrollMembers.choices(doc, shop).map { it.name }
        assertEquals(listOf("Shop", "Clone"), names)
    }

    @Test
    fun aNameSharedWithABodyObjectCannotBePicked() {
        val shop = scroll(0, emptyList(), name = "Shop")
        val doc = SceneDoc.failed("").copy(
            objects = listOf(shop, obj(1, name = "Skin"), obj(2, name = "Skin", props = mapOf("type" to "dynamic"))),
        )
        val skin = ScrollMembers.choices(doc, shop).first { it.name == "Skin" }
        assertEquals("body", skin.problem)
        assertFalse(skin.enabled)
        // ... but once it is in the list it can be taken out again.
        val listed = shop.copy(props = mapOf("objects" to listOf("Skin")))
        val again = ScrollMembers.choices(doc.copy(objects = listOf(listed) + doc.objects.drop(1)), listed).first { it.name == "Skin" }
        assertTrue(again.enabled)
    }

    // ---- operations ------------------------------------------------------------------------

    @Test
    fun memberNamesWithQuotesBackslashesNewlinesAndUnicodeSurviveTheOp() {
        val tricky = listOf("a\"b", "c\\d", "line\nbreak", "tab\tx", "кот 🐱", "")
        val op = SceneOps.set(0, "Shop", listOf("objects" to SceneOps.names(tricky)))
        val parsed = parseValue(op) as DataValue.MapValue
        val props = (parsed.entries.first { it.first == "props" }.second as DataValue.MapValue)
        val list = (props.entries.first { it.first == "objects" }.second as DataValue.ListValue).items
        assertEquals(tricky, list.map { (it as DataValue.Str).value })
    }
}
