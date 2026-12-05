package com.kbs.murkaengine.editor.export

import java.io.ByteArrayInputStream
import java.io.File
import java.nio.file.Files
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class KeyRegistryTest {
    private val dir: File = Files.createTempDirectory("murka-keys").toFile()

    @After
    fun cleanUp() {
        dir.deleteRecursively()
    }

    private fun entry(id: String, file: String = "$id.p12") = KeyEntry(
        id = id,
        name = "Studio $id",
        file = file,
        format = "pkcs12",
        alias = "game",
        subject = "CN=Studio $id",
        notAfter = "2054-01-01",
        sha256 = "ab01cd23ef45678900112233445566778899aabbccddeeff0011223344556677",
        created = 1234L,
    )

    @Test
    fun addListRemove() {
        val r = KeyRegistry(File(dir, "keys"))
        assertEquals(emptyList<KeyEntry>(), r.list())
        val (id, file) = r.newKeyFile("p12")
        file.writeText("key bytes")
        r.add(entry(id, file.name))
        r.add(entry("other"))
        assertEquals(listOf(id, "other"), r.list().map { it.id })
        assertEquals("Studio $id", r.get(id)?.name)
        // Adding the same id again replaces it.
        r.add(entry(id, file.name).copy(name = "Renamed"))
        assertEquals("Renamed", r.get(id)?.name)
        r.remove(id)
        assertNull(r.get(id))
        assertFalse(file.exists())
        assertEquals(listOf("other"), r.list().map { it.id })
    }

    @Test
    fun encodeDecode() {
        val e = entry("a").copy(name = "Quote \" and \\ and ü")
        assertEquals(listOf(e), KeyRegistry.decode(KeyRegistry.encode(listOf(e))))
    }

    @Test
    fun listNeverPointsOutsideTheFolder() {
        val text = KeyRegistry.encode(
            listOf(entry("a", "../evil.p12"), entry("b", "x/y.p12"), entry("c", ".hidden"), entry("d", ""), entry("ok")),
        )
        assertEquals(listOf("ok"), KeyRegistry.decode(text).map { it.id })
    }

    @Test
    fun copyIn() {
        val r = KeyRegistry(dir)
        val (_, file) = r.copyIn(ByteArrayInputStream(ByteArray(100) { 1 }), "My Key.JKS")
        assertEquals("jks", file.extension)
        assertEquals(100L, file.length())
        val (_, other) = r.copyIn(ByteArrayInputStream(ByteArray(3)), "weird.bin")
        assertEquals("key", other.extension)
        assertThrows(KeyRegistry.KeyFileTooBig::class.java) {
            r.copyIn(ByteArrayInputStream(ByteArray((KeyRegistry.MAX_KEY_FILE + 1).toInt())), "big.p12")
        }
        // The too big file was not left behind.
        assertEquals(setOf(file.name, other.name), dir.listFiles()!!.map { it.name }.toSet())
        r.discard(file)
        assertFalse(file.exists())
        // The default key and the list are never discarded.
        r.defaultKeyFile.writeText("d")
        r.discard(r.defaultKeyFile)
        assertTrue(r.defaultKeyFile.exists())
    }

    @Test
    fun rules() {
        assertTrue(KeyRegistry.isValidAlias("game"))
        assertTrue(KeyRegistry.isValidAlias("my_key-2.0"))
        assertFalse(KeyRegistry.isValidAlias(""))
        assertFalse(KeyRegistry.isValidAlias("my key"))
        assertFalse(KeyRegistry.isValidAlias("ключ"))
        assertEquals("AB:01:CD", KeyRegistry.fingerprint("ab01cd23", 3))
        assertEquals("AB:01:CD:23:EF:45", entry("x").shortFingerprint)
        assertEquals(32, entry("x").fullFingerprint.split(':').size)
    }

    @Test
    fun parsesInspectAnswers() {
        val json = """{"ok":true,"format":"jks","keys":[{"alias":"a","algorithm":"RSA","bits":2048,"subject":"CN=A","notAfter":"2050-01-01","certSha256":"00ff"}]}"""
        val (format, keys) = ExportAnswers.parseKeys(json).getOrThrow()
        assertEquals("jks", format)
        assertEquals(listOf(KeyInfo("a", "RSA", 2048, "CN=A", "2050-01-01", "00ff")), keys)
        val bad = ExportAnswers.parseKeys("""{"ok":false,"kind":"wrongPassword","message":"wrong password","hints":["hint: x"]}""")
        val e = bad.exceptionOrNull()!!.exportError()
        assertTrue(e.wrongPassword)
        assertEquals(listOf("hint: x"), e.hints)
        assertEquals("io", ExportAnswers.parseKeys("garbage").exceptionOrNull()!!.exportError().kind)
    }
}
