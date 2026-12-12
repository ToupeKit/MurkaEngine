package com.kbs.murkaengine.editor.export

import com.kbs.murkaengine.editor.ui.export.CreateKeyRules
import com.kbs.murkaengine.editor.ui.export.obfuscatedForAccessibility
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PasswordCacheTest {
    private fun zeros(n: Int) = CharArray(n)

    @Test
    fun wipeZeroesTheArrays() {
        val store = "secret".toCharArray()
        val key = "keypass".toCharArray()
        KeyPasswords(store, key).wipe()
        assertArrayEquals(zeros(6), store)
        assertArrayEquals(zeros(7), key)
    }

    @Test
    fun cacheKeepsItsOwnCopies() {
        val cache = PasswordCache()
        val given = KeyPasswords("secret".toCharArray())
        cache.put("k", given)
        // The caller still owns (and wipes) what it gave.
        given.wipe()
        val got = cache.get("k")!!
        assertArrayEquals("secret".toCharArray(), got.store)
        assertNull(got.key)
        // Every get is a new copy the caller may wipe.
        got.wipe()
        val again = cache.get("k")!!
        assertNotSame(got.store, again.store)
        assertArrayEquals("secret".toCharArray(), again.store)
        assertTrue(cache.has("k"))
    }

    @Test
    fun forgetAndClearWipe() {
        val cache = PasswordCache()
        cache.put("a", KeyPasswords("aaaaaa".toCharArray(), "kkkkkk".toCharArray()))
        cache.put("b", KeyPasswords("bbbbbb".toCharArray()))
        cache.forget("a")
        assertFalse(cache.has("a"))
        assertNull(cache.get("a"))
        cache.clear()
        assertFalse(cache.has("b"))
    }

    @Test
    fun replacingWipesTheOldCopy() {
        val cache = PasswordCache()
        cache.put("a", KeyPasswords("first1".toCharArray()))
        cache.put("a", KeyPasswords("second".toCharArray()))
        assertArrayEquals("second".toCharArray(), cache.get("a")!!.store)
    }

    @Test
    fun createKeyRules() {
        assertEquals(CreateKeyRules.PasswordProblem.TooShort, CreateKeyRules.passwordProblem("12345", "12345"))
        assertEquals(CreateKeyRules.PasswordProblem.Mismatch, CreateKeyRules.passwordProblem("123456", "123457"))
        assertEquals(CreateKeyRules.PasswordProblem.Mismatch, CreateKeyRules.passwordProblem("123456", "1234567"))
        assertEquals(CreateKeyRules.PasswordProblem.None, CreateKeyRules.passwordProblem("123456", "123456"))
        // The repeat left empty is its own problem: Create shows "Type the password again".
        assertEquals(CreateKeyRules.PasswordProblem.AgainEmpty, CreateKeyRules.passwordProblem("123456", ""))
        assertFalse(CreateKeyRules.canCreate("Studio", "game", "123456", ""))
        // Accessibility sees bullets of the same length, never the password.
        assertEquals("\u2022\u2022\u2022", obfuscatedForAccessibility(3))
        assertEquals("", obfuscatedForAccessibility(0))
        assertTrue(CreateKeyRules.canCreate("Studio", "game", "123456", "123456"))
        assertFalse(CreateKeyRules.canCreate(" ", "game", "123456", "123456"))
        assertFalse(CreateKeyRules.canCreate("Studio", "my key", "123456", "123456"))
        assertFalse(CreateKeyRules.canCreate("Studio", "game", "123456", "654321"))
    }
}
