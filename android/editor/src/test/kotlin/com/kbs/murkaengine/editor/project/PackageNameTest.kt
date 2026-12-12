package com.kbs.murkaengine.editor.project

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The same cases as `check_package` in engine/crates/murka-cli/src/export.rs. */
class PackageNameTest {
    private fun problem(id: String) = PackageName.check(id).problem

    @Test
    fun goodNames() {
        for (id in listOf("com.yourname.catgame", "a.b", "org.my_games.cat2", "x.y.z.w")) {
            val r = PackageName.check(id)
            assertTrue(id, r.isValid)
            assertTrue(id, r.warnings.isEmpty())
        }
    }

    @Test
    fun badNamesInTheEnginesOrder() {
        assertEquals(PackageName.Problem.Empty, problem(""))
        assertEquals(PackageName.Problem.Empty, problem("   "))
        assertEquals(PackageName.Problem.HasSpace, problem("com.my game"))
        assertEquals(PackageName.Problem.Reserved, problem("com.kbs.murkaengine"))
        assertEquals(PackageName.Problem.Reserved, problem("com.kbs.murkaengine.player"))
        assertEquals(PackageName.Problem.Reserved, problem("com.kbs.murkaengine.game"))
        assertEquals(PackageName.Problem.OnePart, problem("catgame"))
        assertEquals(PackageName.Problem.EmptyPart, problem("com..cat"))
        assertEquals(PackageName.Problem.EmptyPart, problem(".com.cat"))
        assertEquals(PackageName.Problem.EmptyPart, problem("com.cat."))
        assertEquals(PackageName.Problem.BadChar("-"), problem("com.my-game.cat"))
        assertEquals(PackageName.Problem.BadChar("к"), problem("com.кот.game"))
        assertEquals(PackageName.Problem.BadStart("2cat"), problem("com.2cat"))
        assertEquals(PackageName.Problem.BadStart("_cat"), problem("com._cat"))
        val long = "com." + "a".repeat(147)
        assertEquals(PackageName.Problem.TooLong(151), problem(long))
        assertTrue(PackageName.check("com." + "a".repeat(146)).isValid)
    }

    @Test
    fun warnings() {
        assertEquals(listOf(PackageName.Warning.ComExample), PackageName.check("com.example.cat").warnings)
        assertEquals(listOf(PackageName.Warning.JavaKeyword("new")), PackageName.check("com.new.cat").warnings)
        assertEquals(listOf(PackageName.Warning.Uppercase), PackageName.check("com.My.cat").warnings)
        assertEquals(
            listOf(PackageName.Warning.ComExample, PackageName.Warning.JavaKeyword("Class"), PackageName.Warning.Uppercase),
            PackageName.check("com.example.Class").warnings,
        )
    }

    @Test
    fun proposalsAreValid() {
        assertEquals("com.example.catrunner", PackageName.proposeFrom("Cat Runner!"))
        assertEquals("com.example.game", PackageName.proposeFrom("Котик"))
        assertEquals("com.example.game2048", PackageName.proposeFrom("2048"))
        for (name in listOf("", "Котик и рыбки", "2048", "A".repeat(500), "new")) {
            assertTrue(name, PackageName.check(PackageName.proposeFrom(name)).isValid)
        }
    }
}
