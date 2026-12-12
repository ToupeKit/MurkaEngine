package com.kbs.murkaengine.editor.project

import java.io.File
import java.io.InputStream
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Regression (pre-release audit): the run mirror and resource import read every file whole
 * into memory (`read`, `readBytes`), so a big sound or video in a project ran the editor out
 * of memory. Both stream now.
 */
class StreamingCopyTest {
    private val root: File = Files.createTempDirectory("murka-stream-src").toFile()
    private val target: File = Files.createTempDirectory("murka-stream-dst").toFile()

    @After
    fun cleanUp() {
        root.deleteRecursively()
        target.deleteRecursively()
    }

    /** A storage whose whole-file calls fail: only streams work. */
    private class StreamsOnly(private val s: ProjectStorage) : ProjectStorage by s {
        override suspend fun read(path: String): ByteArray = error("$path was read whole into memory")
        override suspend fun write(path: String, data: ByteArray) = error("$path was written from a whole array")
    }

    @Test
    fun runMirrorStreamsFiles() = runBlocking {
        val inner = InternalProjectStorage(root)
        val big = ByteArray(3 shl 20) { (it * 31).toByte() }
        inner.write("sounds/music.ogg", big)
        inner.writeText("project.mproj", "mproj 1\n")
        val mirror = RunMirror(File(target, "m"))
        assertEquals(2, mirror.sync(StreamsOnly(inner)).copied)
        assertArrayEquals(big, File(target, "m/sounds/music.ogg").readBytes())
        // No temporary file is left next to it.
        assertEquals(listOf("music.ogg"), File(target, "m/sounds").list()!!.toList())
    }

    @Test
    fun importStreamsIntoTheProject() = runBlocking {
        val s = StreamsOnly(InternalProjectStorage(root))
        val data = ByteArray(1 shl 20) { it.toByte() }
        val path = ProjectFiles.importFile(s, "sounds", "song.mp3", data.inputStream() as InputStream)
        assertEquals("sounds/song.mp3", path)
        assertArrayEquals(data, File(root, "sounds/song.mp3").readBytes())
        assertEquals("sounds/song_2.mp3", ProjectFiles.importFile(s, "sounds", "song.mp3", data.inputStream() as InputStream))
    }
}
