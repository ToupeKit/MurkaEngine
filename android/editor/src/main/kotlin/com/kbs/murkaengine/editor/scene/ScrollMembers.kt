package com.kbs.murkaengine.editor.scene

/**
 * One name in the "Objects inside" dialog of a scroll (docs/m15.1.md §11). [problem] says
 * why it cannot be chosen (`self`, `scroll`, `joystick`, `body`; see
 * [SceneObject.memberProblem]); a name that is already in the list stays choosable so it can
 * be taken out.
 */
data class MemberChoice(val name: String, val checked: Boolean, val problem: String?) {
    val enabled: Boolean get() = checked || problem == null
}

/**
 * The scroll's `objects` list as the panel edits it: names are rules (every object with the
 * name, also ones made later, docs/m15.1.md §6), so the dialog lists names, not objects.
 */
object ScrollMembers {
    /** The names written in the scroll's `objects` line (empty when none or locked). */
    fun current(scroll: SceneObject): List<String> =
        (scroll.props["objects"] as? List<*>).orEmpty().filterIsInstance<String>()

    /**
     * The names the dialog offers, in file order: the scene's shown objects, the literal names
     * of objects made in code (they may be made in a loop and join later), then names in the
     * list that the scene does not show. The scroll's own name is offered disabled.
     */
    fun choices(doc: SceneDoc, scroll: SceneObject): List<MemberChoice> {
        val chosen = current(scroll)
        val names = LinkedHashSet<String>()
        doc.objects.forEach { names += it.name }
        doc.hidden.forEach { h -> h.name?.let { names += it } }
        names += chosen
        return names.map { name ->
            val problem = if (name == scroll.name) {
                "self"
            } else {
                doc.objects.filter { it.name == name && it.index != scroll.index }.firstNotNullOfOrNull { it.memberProblem }
            }
            MemberChoice(name, name in chosen, problem)
        }
    }

    /**
     * The new list after the dialog: names that stay keep their order, new ones follow in
     * the order the dialog shows them.
     */
    fun apply(current: List<String>, choices: List<MemberChoice>, selected: Set<String>): List<String> {
        val kept = current.filter { it in selected }.distinct()
        val added = choices.map { it.name }.filter { it in selected && it !in kept }
        return kept + added
    }
}
