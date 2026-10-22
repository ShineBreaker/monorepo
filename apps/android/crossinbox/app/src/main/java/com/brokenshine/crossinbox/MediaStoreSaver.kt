package com.brokenshine.crossinbox

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream

/** 落盘目标分类。 */
internal enum class SaveCategory { IMAGE, VIDEO, OTHER }

/** 按 mime 分流目录：图片→Pictures，视频→Movies，其余→Download。 */
internal fun categoryFor(mime: String): SaveCategory = when {
    mime.startsWith("image/") -> SaveCategory.IMAGE
    mime.startsWith("video/") -> SaveCategory.VIDEO
    else -> SaveCategory.OTHER
}

internal fun relativePathFor(category: SaveCategory): String = when (category) {
    SaveCategory.IMAGE -> SavePlan.IMAGE_DIR
    SaveCategory.VIDEO -> SavePlan.VIDEO_DIR
    SaveCategory.OTHER -> SavePlan.OTHER_DIR
}

/**
 * 文件名来自外部 app，属于信任边界：路径分隔符与空字符必须去掉，
 * 否则可能写出目录穿越或让 MediaStore 报错。
 */
internal fun sanitizeName(raw: String?): String? = raw
    ?.replace(ILLEGAL_NAME_CHARS, "_")
    ?.trim()
    ?.takeIf { it.isNotEmpty() && it != "." && it != ".." }

internal fun fallbackName(timestamp: Long, extension: String): String =
    "crossinbox_$timestamp$extension"

private val ILLEGAL_NAME_CHARS = Regex("[/\\\\\u0000]")

internal object SavePlan {
    const val IMAGE_DIR = "Pictures/CrossInbox/"
    const val VIDEO_DIR = "Movies/CrossInbox/"
    const val OTHER_DIR = "Download/CrossInbox/"

    const val ANY_MIME = "*/*"
    const val DEFAULT_MIME = "application/octet-stream"
}

/**
 * 把分享进来的 Uri 写进本 profile 的公开媒体目录。
 *
 * 全程走 MediaStore + RELATIVE_PATH，Android 10+ 零权限。
 */
class MediaStoreSaver(private val context: Context) {

    /** 一次落盘的结果：成功与否，以及落到了哪个目录（用于 Toast 文案）。 */
    data class Result(val ok: Boolean, val directory: String?, val error: String?)

    /**
     * 保存单个 Uri。
     *
     * @param fallbackMime 当 contentResolver 查不到类型时使用的 intent 类型
     */
    fun save(uri: Uri, fallbackMime: String?): Result {
        val resolver = context.contentResolver
        val mime = resolveMime(resolver, uri, fallbackMime)
        val name = resolveName(resolver, uri, mime)
        val category = categoryFor(mime)
        val relativePath = relativePathFor(category)

        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, relativePath)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }

        val target = resolver.insert(collectionFor(category), values)
            ?: return Result(false, null, "MediaStore 拒绝插入")

        return try {
            copyInto(resolver, uri, target)
            // IS_PENDING 归零后文件才对其它 app 可见
            val publish = ContentValues().apply {
                put(MediaStore.MediaColumns.IS_PENDING, 0)
            }
            resolver.update(target, publish, null, null)
            Result(true, relativePath.trimEnd('/'), null)
        } catch (e: Exception) {
            // 失败时删掉半成品，否则 IS_PENDING=1 的孤儿条目会留在 MediaStore
            resolver.delete(target, null, null)
            Result(false, null, e.message ?: e.javaClass.simpleName)
        }
    }

    private fun collectionFor(category: SaveCategory): Uri = when (category) {
        // minSdk 29，VOLUME_EXTERNAL_PRIMARY 可用；显式指定主卷，
        // 避免多卷设备上落错位置
        SaveCategory.IMAGE -> MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        SaveCategory.VIDEO -> MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
        SaveCategory.OTHER -> MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    }

    /** 流式拷贝，禁止把整个文件读进内存。 */
    private fun copyInto(resolver: ContentResolver, uri: Uri, target: Uri) {
        val input = openInput(resolver, uri)
            ?: throw IOException("无法打开源内容: $uri")
        val output = resolver.openOutputStream(target)
            ?: throw IOException("无法写入目标: $target")
        input.use { source ->
            output.use { sink ->
                val buffer = ByteArray(BUFFER_SIZE)
                while (true) {
                    val read = source.read(buffer)
                    if (read < 0) break
                    sink.write(buffer, 0, read)
                }
                sink.flush()
            }
        }
    }

    /** file:// 是老 app 的做法，单独处理；解析不了就报错，不猜。 */
    private fun openInput(resolver: ContentResolver, uri: Uri): InputStream? =
        if (uri.scheme == ContentResolver.SCHEME_FILE) {
            val path = uri.path ?: return null
            FileInputStream(path)
        } else {
            resolver.openInputStream(uri)
        }

    private fun resolveMime(resolver: ContentResolver, uri: Uri, fallbackMime: String?): String {
        resolver.getType(uri)?.let { return it }
        fallbackMime?.let {
            if (it.isNotBlank() && it != SavePlan.ANY_MIME) return it
        }
        return SavePlan.DEFAULT_MIME
    }

    /** 取展示名；查不到就用时间戳加按 mime 推出的扩展名。 */
    private fun resolveName(resolver: ContentResolver, uri: Uri, mime: String): String {
        sanitizeName(queryDisplayName(resolver, uri))?.let { return it }

        val extension = MimeTypeMap.getSingleton().getExtensionFromMimeType(mime).orEmpty()
        return fallbackName(System.currentTimeMillis(), extension)
    }

    private fun queryDisplayName(resolver: ContentResolver, uri: Uri): String? {
        if (uri.scheme == ContentResolver.SCHEME_FILE) return uri.lastPathSegment
        return try {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (index >= 0 && cursor.moveToFirst()) cursor.getString(index) else null
            }
        } catch (e: Exception) {
            null
        }
    }

    private companion object {
        const val BUFFER_SIZE = 8 * 1024
    }
}
