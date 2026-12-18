package com.brokenshine.crossinbox

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.widget.Toast
import java.util.concurrent.Executors

/**
 * 分享收件箱：任何 app 分享内容给它，内容落到本 profile 的公开媒体目录；
 * 分享纯文本则复制到剪贴板。
 *
 * 跨 profile 那一跳完全交给系统分享面板，本 app 不做任何跨 profile 通信。
 */
class MainActivity : Activity() {

    private val io = Executors.newSingleThreadExecutor()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val intent = intent ?: return finish()

        val uris = extractUris(intent)
        if (uris.isNotEmpty()) {
            saveAll(uris, intent.type)
            return
        }

        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        if (!text.isNullOrEmpty()) {
            copyToClipboard(text)
            return
        }

        Toast.makeText(this, "无可保存内容", Toast.LENGTH_SHORT).show()
        finish()
    }

    override fun onDestroy() {
        // 用 shutdown 而非 shutdownNow：正在进行的拷贝不该被中断，否则文件会写一半
        io.shutdown()
        super.onDestroy()
    }

    /** 逐个落盘：单个失败只记日志，不影响其余文件。 */
    private fun saveAll(uris: List<Uri>, intentType: String?) {
        io.execute {
            val saver = MediaStoreSaver(applicationContext)
            var ok = 0
            var failed = 0
            val directories = linkedSetOf<String>()

            for (uri in uris) {
                val result = saver.save(uri, intentType)
                if (result.ok) {
                    ok++
                    result.directory?.let(directories::add)
                } else {
                    failed++
                    Log.e(TAG, "保存失败: $uri -> ${result.error}")
                }
            }

            val message = when {
                failed == 0 -> "已保存 $ok 个文件" + directorySuffix(directories)
                else -> "成功 $ok / 失败 $failed"
            }
            runOnUiThread {
                Toast.makeText(applicationContext, message, Toast.LENGTH_SHORT).show()
                finish()
            }
        }
    }

    /** 全部落在同一目录时补上目录名；分散在多个目录就不提了。 */
    private fun directorySuffix(directories: Set<String>): String =
        if (directories.size == 1) " → ${directories.first()}" else ""

    private fun copyToClipboard(text: String) {
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(ClipData.newPlainText(CLIP_LABEL, text))
        Toast.makeText(this, "已复制到剪贴板", Toast.LENGTH_SHORT).show()
        finish()
    }

    /**
     * 取分享过来的 Uri：SEND 是单个，SEND_MULTIPLE 是列表。
     *
     * 单个与列表必须按 action 分开取——用 getParcelableArrayListExtra 去取
     * 单个 Uri 会抛 ClassCastException。少数 app 只填 clipData 不填 extra，
     * 这里一并兜住。
     */
    private fun extractUris(intent: Intent): List<Uri> {
        if (intent.action == Intent.ACTION_SEND) {
            singleStream(intent)?.let { return listOf(it) }
        } else if (intent.action == Intent.ACTION_SEND_MULTIPLE) {
            multipleStreams(intent)?.let { return it }
        } else {
            // action 缺失或非标准：两种 extra 都试一次
            multipleStreams(intent)?.let { return it }
            singleStream(intent)?.let { return listOf(it) }
        }
        val clip = intent.clipData ?: return emptyList()
        return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
    }

    private fun singleStream(intent: Intent): Uri? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra(Intent.EXTRA_STREAM)
        }

    private fun multipleStreams(intent: Intent): List<Uri>? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
        }

    private companion object {
        const val TAG = "CrossInbox"
        const val CLIP_LABEL = "CrossInbox"
    }
}
