package com.kbs.murkaengine.editor.scene

/** The sections of the Layers panel (docs/scene-editor.md §4.6). */
enum class LayerSection { Fixed, Objects }

/**
 * The Layers panel's lists: the shown objects in draw order, top of a list = drawn on top
 * (latest line first), in two sections (`.mscn` objects are a third, read-only list).
 */
object Layers {
    fun sectionOf(o: SceneObject) = if (o.fixed) LayerSection.Fixed else LayerSection.Objects

    /** The object indexes of [section], top of the list first. */
    fun list(objects: List<SceneObject>, section: LayerSection): List<Int> =
        objects.filter { sectionOf(it) == section }.map { it.index }.asReversed()

    /**
     * The `to` of the `order` operation for moving object [index] to position [listPos] of
     * its section's list (0 = top). The object goes directly after the block that ends up
     * just below it, or directly before the one above it when it becomes the lowest; `to` is
     * its index among all shown objects after the move (file order). Null when nothing moves.
     */
    fun orderTarget(objects: List<SceneObject>, index: Int, listPos: Int): Int? {
        val moved = objects.firstOrNull { it.index == index } ?: return null
        val section = sectionOf(moved)
        // The section in file order, without the moved object.
        val rest = objects.filter { sectionOf(it) == section && it.index != index }.map { it.index }
        if (rest.isEmpty()) return null
        val ascending = rest.size - listPos.coerceIn(0, rest.size) // new place among the rest, file order
        val without = objects.map { it.index }.filter { it != index }
        val to = if (ascending == 0) {
            without.indexOf(rest.first())
        } else {
            without.indexOf(rest[ascending - 1]) + 1
        }
        return if (to == index) null else to
    }

    /** `to` for "Bring forward" (one place up in its list) or "Send backward" (down). */
    fun step(objects: List<SceneObject>, index: Int, forward: Boolean): Int? {
        val o = objects.firstOrNull { it.index == index } ?: return null
        val list = list(objects, sectionOf(o))
        val pos = list.indexOf(index)
        val target = if (forward) pos - 1 else pos + 1
        if (target < 0 || target >= list.size) return null
        return orderTarget(objects, index, target)
    }
}
