package com.kbs.murkaengine.editor.scene

/** The sections of the Layers panel (docs/scene-editor.md §4.6). */
enum class LayerSection { Fixed, Objects }

/** One row of a Layers section: an object, indented ([depth] 1) when it is inside a scroll. */
data class LayerRow(val index: Int, val depth: Int)

/**
 * The Layers panel's lists: the shown objects in draw order, top of a list = drawn on top
 * (latest line first), in two sections (`.mscn` objects are a third, read-only list).
 *
 * Scroll members (docs/m15.1.md §11) are drawn with their scroll, so they are listed indented
 * right under it, not in the section's own list, and they move only among the members of
 * that scroll (their order is their creation order; where their blocks stand among other
 * objects does not matter, membership goes by name).
 */
object Layers {
    fun sectionOf(o: SceneObject) = if (o.fixed) LayerSection.Fixed else LayerSection.Objects

    private fun isMember(objects: List<SceneObject>, o: SceneObject): Boolean =
        o.memberOf != null && objects.any { it.index == o.memberOf }

    /** The object indexes of [section] that are not inside a scroll, top of the list first. */
    fun list(objects: List<SceneObject>, section: LayerSection): List<Int> =
        objects.filter { sectionOf(it) == section && !isMember(objects, it) }.map { it.index }.asReversed()

    /** The members of scroll [scroll], top (drawn last) first. */
    fun members(objects: List<SceneObject>, scroll: Int): List<Int> =
        objects.filter { it.memberOf == scroll }.map { it.index }.asReversed()

    /** The rows of [section]: each top-level object, its members right under it. */
    fun rows(objects: List<SceneObject>, section: LayerSection): List<LayerRow> =
        list(objects, section).flatMap { i -> listOf(LayerRow(i, 0)) + members(objects, i).map { LayerRow(it, 1) } }

    /** The list [index] moves in: its scroll's members, or its section's top-level objects. */
    fun peers(objects: List<SceneObject>, index: Int): List<Int> {
        val o = objects.firstOrNull { it.index == index } ?: return emptyList()
        return if (isMember(objects, o)) members(objects, o.memberOf!!) else list(objects, sectionOf(o))
    }

    /**
     * The `to` of the `order` operation for moving object [index] to position [listPos] of
     * its list ([peers], 0 = top). The object goes directly after the block that ends up
     * just below it, or directly before the one above it when it becomes the lowest; `to` is
     * its index among all shown objects after the move (file order). Null when nothing moves.
     */
    fun orderTarget(objects: List<SceneObject>, index: Int, listPos: Int): Int? {
        objects.firstOrNull { it.index == index } ?: return null
        val peers = peers(objects, index)
        // The list in file order, without the moved object.
        val rest = peers.asReversed().filter { it != index }
        if (rest.isEmpty()) return null
        // Its own place: nothing moves (blocks of members between them do not count).
        if (listPos.coerceIn(0, rest.size) == peers.indexOf(index)) return null
        val ascending = rest.size - listPos.coerceIn(0, rest.size) // new place among the rest, file order
        val without = objects.map { it.index }.filter { it != index }
        val to = if (ascending == 0) {
            without.indexOf(rest.first())
        } else {
            without.indexOf(rest[ascending - 1]) + 1
        }
        return if (to == index) null else to
    }

    /**
     * The `order` operation for a drop of object [index] at [listPos] of its list, built
     * from [objects] as they are now (the name must be the one at [index] in the current
     * document, or Rust refuses the op as stale). Null when nothing moves.
     */
    fun orderOp(objects: List<SceneObject>, index: Int, listPos: Int): String? {
        val o = objects.firstOrNull { it.index == index } ?: return null
        val to = orderTarget(objects, index, listPos) ?: return null
        return SceneOps.order(o.index, o.name, to)
    }

    /** `to` for "Bring forward" (one place up in its list) or "Send backward" (down). */
    fun step(objects: List<SceneObject>, index: Int, forward: Boolean): Int? {
        val list = peers(objects, index)
        val pos = list.indexOf(index)
        if (pos < 0) return null
        val target = if (forward) pos - 1 else pos + 1
        if (target < 0 || target >= list.size) return null
        return orderTarget(objects, index, target)
    }

    /**
     * Where a row dragged from [from] to [to] (positions in [rows], the target computed as if
     * the dragged row were not there) lands in its own list ([peers]): a top-level row skips
     * the member rows (a drop between a scroll's members means "under that scroll"), a member
     * stays among its scroll's members. Null when nothing moves.
     */
    fun dropPosition(rows: List<LayerRow>, from: Int, to: Int): Int? {
        val dragged = rows.getOrNull(from) ?: return null
        val others = rows.filterIndexed { i, _ -> i != from }
        val at = to.coerceIn(0, others.size)
        val pos = if (dragged.depth == 0) {
            others.take(at).count { it.depth == 0 }
        } else {
            // The members of the same scroll: the run around the dragged row.
            var first = from
            while (first > 0 && rows[first - 1].depth == 1) first--
            var last = from
            while (last + 1 < rows.size && rows[last + 1].depth == 1) last++
            (at - first).coerceIn(0, last - first)
        }
        val own = if (dragged.depth == 0) {
            rows.take(from).count { it.depth == 0 }
        } else {
            var first = from
            while (first > 0 && rows[first - 1].depth == 1) first--
            from - first
        }
        return pos.takeIf { it != own }
    }
}
