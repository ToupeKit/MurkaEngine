package com.kbs.murkaengine.editor.export

import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.file.Files
import java.util.zip.CRC32
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

/** docs/m16.md §9 (121a): zips with old-encoding names get their own error, not "not a zip". */
class ProjectZipEncodingTest {
    private fun le(out: ByteArrayOutputStream, v: Int, bytes: Int) {
        for (i in 0 until bytes) out.write((v ushr (8 * i)) and 0xff)
    }

    /** A stored one-entry zip written by hand: [name] bytes go in as they are, flag bit 11 clear. */
    private fun zipWithRawName(name: ByteArray, data: ByteArray): ByteArray {
        val crc = CRC32().apply { update(data) }.value.toInt()
        val out = ByteArrayOutputStream()
        le(out, 0x04034b50, 4); le(out, 20, 2); le(out, 0, 2); le(out, 0, 2); le(out, 0, 2); le(out, 0x21, 2)
        le(out, crc, 4); le(out, data.size, 4); le(out, data.size, 4); le(out, name.size, 2); le(out, 0, 2)
        out.write(name); out.write(data)
        val cd = out.size()
        le(out, 0x02014b50, 4); le(out, 20, 2); le(out, 20, 2); le(out, 0, 2); le(out, 0, 2); le(out, 0, 2); le(out, 0x21, 2)
        le(out, crc, 4); le(out, data.size, 4); le(out, data.size, 4); le(out, name.size, 2)
        le(out, 0, 2); le(out, 0, 2); le(out, 0, 2); le(out, 0, 2); le(out, 0, 4); le(out, 0, 4)
        out.write(name)
        val cdSize = out.size() - cd
        le(out, 0x06054b50, 4); le(out, 0, 2); le(out, 0, 2); le(out, 1, 2); le(out, 1, 2)
        le(out, cdSize, 4); le(out, cd, 4); le(out, 0, 2)
        return out.toByteArray()
    }

    private fun tempFile(bytes: ByteArray): File = Files.createTempFile("murka-enc", ".zip").toFile().apply {
        deleteOnExit()
        writeBytes(bytes)
    }

    @Test
    fun cp866NamesAreBadNames() {
        val f = tempFile(zipWithRawName("Игра/кот.png".toByteArray(charset("IBM866")), byteArrayOf(1, 2, 3)))
        assertThrows(ProjectZip.ImportProblem.BadNames::class.java) { ProjectZip.open(f) }
    }

    @Test
    fun utf8NamesOpen() {
        val f = tempFile(zipWithRawName("Игра/кот.png".toByteArray(Charsets.UTF_8), byteArrayOf(1, 2, 3)))
        ProjectZip.open(f).use { assertEquals(1, it.size()) }
    }

    @Test
    fun garbageIsNotZip() {
        val f = tempFile(ByteArray(300) { it.toByte() })
        assertThrows(ProjectZip.ImportProblem.NotZip::class.java) { ProjectZip.open(f) }
    }
}
