package com.dakala.app.ui.util

import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import android.net.Uri
import android.util.Log
import android.util.LruCache

/**
 * 应用与自定义打卡图标的进程内位图缓存
 *
 * 单例 + 4MB LRU（按 Bitmap 实际分配字节数计），负责 drawable 转位图、
 * 灰度化以及自定义打卡图片的采样解码与圆角裁剪，避免 UI 列表滚动时重复解码。
 */
object AppIconCache {
    private const val TAG = "AppIconCache"

    /** 图标缓存字节上限：4MB */
    private const val MAX_BYTES = 4 * 1024 * 1024

    private val cache =
        object : LruCache<String, Bitmap>(MAX_BYTES) {
            override fun sizeOf(
                key: String,
                value: Bitmap,
            ): Int = value.allocationByteCount
        }

    /**
     * 获取应用图标；key 包含包名、最后更新时间与是否灰度
     *
     * @param context 上下文
     * @param packageName 应用包名
     * @param grayscale 是否转灰度
     * @return 图标位图；应用不存在或取图标失败时返回 null
     */
    @Suppress("DEPRECATION")
    fun getAppIcon(
        context: Context,
        packageName: String,
        grayscale: Boolean,
    ): Bitmap? {
        val packageManager = context.packageManager
        val lastUpdateTime =
            try {
                packageManager.getPackageInfo(packageName, 0).lastUpdateTime
            } catch (e: PackageManager.NameNotFoundException) {
                return null
            }
        val key = "app:$packageName:$lastUpdateTime:$grayscale"
        cache.get(key)?.let { return it }

        val drawable =
            try {
                packageManager.getApplicationIcon(packageName)
            } catch (e: PackageManager.NameNotFoundException) {
                return null
            }
        val original = drawableToBitmap(drawable)
        val result = if (grayscale) toGrayscale(original) else original
        cache.put(key, result)
        return result
    }

    /**
     * 获取自定义打卡项图标；key 包含 uri、目标像素尺寸与是否圆角
     *
     * @param context 上下文
     * @param uriString 图片 URI 字符串
     * @param targetPx 解码采样目标边长（px）
     * @param rounded 是否裁剪为圆角矩形
     * @return 图标位图；读取或解码失败时返回 null
     */
    fun getCustomCheckIcon(
        context: Context,
        uriString: String,
        targetPx: Int,
        rounded: Boolean,
    ): Bitmap? {
        val key = "custom:$uriString:$targetPx:$rounded"
        cache.get(key)?.let { return it }

        val decoded = decodeSampledBitmap(context, Uri.parse(uriString), targetPx) ?: return null
        val result = if (rounded) toRoundedBitmap(decoded) else decoded
        cache.put(key, result)
        return result
    }

    private fun decodeSampledBitmap(
        context: Context,
        uri: Uri,
        targetPx: Int,
    ): Bitmap? =
        try {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            context.contentResolver.openInputStream(uri)?.use { stream ->
                BitmapFactory.decodeStream(stream, null, bounds)
            }
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) {
                null
            } else {
                val safeTarget = targetPx.coerceAtLeast(1)
                var sampleSize = 1
                while (bounds.outWidth / (sampleSize * 2) >= safeTarget &&
                    bounds.outHeight / (sampleSize * 2) >= safeTarget
                ) {
                    sampleSize *= 2
                }
                val options = BitmapFactory.Options().apply { inSampleSize = sampleSize }
                context.contentResolver.openInputStream(uri)?.use { stream ->
                    BitmapFactory.decodeStream(stream, null, options)
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "自定义打卡图标解码失败: $uri", e)
            null
        }

    private fun drawableToBitmap(drawable: Drawable): Bitmap {
        if (drawable is BitmapDrawable) {
            drawable.bitmap?.let { return it }
        }
        val bitmap =
            Bitmap.createBitmap(
                drawable.intrinsicWidth.coerceAtLeast(1),
                drawable.intrinsicHeight.coerceAtLeast(1),
                Bitmap.Config.ARGB_8888,
            )
        val canvas = Canvas(bitmap)
        drawable.setBounds(0, 0, canvas.width, canvas.height)
        drawable.draw(canvas)
        return bitmap
    }

    private fun toGrayscale(source: Bitmap): Bitmap {
        val result = Bitmap.createBitmap(source.width, source.height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(result)
        val paint = Paint()
        val colorMatrix = ColorMatrix().apply { setSaturation(0f) }
        paint.colorFilter = ColorMatrixColorFilter(colorMatrix)
        canvas.drawBitmap(source, 0f, 0f, paint)
        return result
    }

    private fun toRoundedBitmap(source: Bitmap): Bitmap {
        val size = minOf(source.width, source.height)
        val output = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(output)

        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        paint.color = android.graphics.Color.WHITE
        val dstRect = RectF(0f, 0f, size.toFloat(), size.toFloat())
        val radius = size * 0.2f
        canvas.drawRoundRect(dstRect, radius, radius, paint)

        val left = (source.width - size) / 2
        val top = (source.height - size) / 2
        val srcRect = Rect(left, top, left + size, top + size)
        paint.xfermode = PorterDuffXfermode(PorterDuff.Mode.SRC_IN)
        canvas.drawBitmap(source, srcRect, dstRect, paint)
        return output
    }
}
