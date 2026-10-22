package com.brokenshine.crossinbox

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.widget.Toast

/**
 * 分享收件箱：任何 app 分享内容给它，内容落到本 profile 的公开媒体目录。
 *
 * 跨 profile 那一跳完全交给系统分享面板，本 app 不做任何跨 profile 通信。
 */
class MainActivity : Activity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val text = intent?.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        if (!text.isNullOrEmpty()) {
            copyToClipboard(text)
            return
        }

        Toast.makeText(this, "无可保存内容", Toast.LENGTH_SHORT).show()
        finish()
    }

    private fun copyToClipboard(text: String) {
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(ClipData.newPlainText(CLIP_LABEL, text))
        Toast.makeText(this, "已复制到剪贴板", Toast.LENGTH_SHORT).show()
        finish()
    }

    private companion object {
        const val CLIP_LABEL = "CrossInbox"
    }
}
