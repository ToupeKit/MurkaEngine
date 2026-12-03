package com.kbs.murkaengine.editor.project

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import java.io.ByteArrayOutputStream
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The game icon of a project: `icon = res("icon.png")` in project.mproj (docs/mscn.md §8.1),
 * a square PNG made from a picture the user picks. Export (M15, `murka export`) builds the
 * launcher icon from it.
 */
object GameIcon {
    const val PATH = "icon.png"

    /** Square side of the stored icon: Google Play's icon size, plenty for every density. */
    const val SIZE = 512

    /** Reads a picked picture, crops the middle square and scales it to [SIZE] (PNG bytes). */
    suspend fun fromPicture(context: Context, uri: Uri): ByteArray = withContext(Dispatchers.IO) {
        val bitmap = decode(context, uri)
        val side = minOf(bitmap.width, bitmap.height)
        val left = (bitmap.width - side) / 2
        val top = (bitmap.height - side) / 2
        val out = Bitmap.createBitmap(SIZE, SIZE, Bitmap.Config.ARGB_8888)
        val canvas = android.graphics.Canvas(out)
        val paint = android.graphics.Paint(android.graphics.Paint.FILTER_BITMAP_FLAG or android.graphics.Paint.ANTI_ALIAS_FLAG)
        canvas.drawBitmap(bitmap, Rect(left, top, left + side, top + side), Rect(0, 0, SIZE, SIZE), paint)
        bitmap.recycle()
        ByteArrayOutputStream().use { stream ->
            if (!out.compress(Bitmap.CompressFormat.PNG, 100, stream)) throw IOException("cannot encode the icon")
            out.recycle()
            stream.toByteArray()
        }
    }

    private fun decode(context: Context, uri: Uri): Bitmap {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val source = ImageDecoder.createSource(context.contentResolver, uri)
            return ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                // Decode big photos at a reduced size right away (never a 50 MP bitmap in memory).
                val side = minOf(info.size.width, info.size.height)
                if (side > SIZE * 2) {
                    val scale = SIZE * 2.0 / side
                    decoder.setTargetSize((info.size.width * scale).toInt().coerceAtLeast(1), (info.size.height * scale).toInt().coerceAtLeast(1))
                }
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            }
        }
        val resolver = context.contentResolver
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        var sample = 1
        while (minOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= SIZE) sample *= 2
        val opts = BitmapFactory.Options().apply { inSampleSize = sample }
        return resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, opts) }
            ?: throw IOException("not a picture")
    }
}
