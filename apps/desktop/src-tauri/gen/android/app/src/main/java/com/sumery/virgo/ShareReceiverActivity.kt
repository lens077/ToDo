package com.sumery.virgo

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.widget.Toast

/**
 * 系统分享接收：任何 app 分享文本时提取第一个 http(s) 链接，转成深链交给
 * 主界面（账号级同步，决策⑨之后的形态）。两个入口对应 AndroidManifest 的
 * activity-alias：
 * - `.ShareSave`「保存到 Virgo」：`virgo://reading/save?url=…` —— Rust 把链接
 *   秒回入列本机阅读库，推送服务器由登录后的自动对账接管；本壳立即收尾。
 * - `.ShareOpen`「在 Virgo 打开」：`virgo://reading/open?url=…` —— 同上入列，
 *   另由前端直接打开这篇。
 *
 * 旧版在这里直连 todo-sync 服务器（SharedPreferences 存 token + 首次弹极简
 * 表单）已删除：token 同步整条链路退役，凭据改为登录后由授权服务下发
 * （Rust `auth::sync_credentials`），分享壳不再持有任何服务器凭据。
 */
class ShareReceiverActivity : Activity() {

    companion object {
        const val TAG = "ShareReceiver"
    }

    /** 分享面板里的两个入口；直接启动（无别名）时按保存处理。 */
    private enum class Mode { SAVE, OPEN }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val mode = modeOf(intent)
        val url = extractUrl(intent)
        if (url == null) {
            toast(if (mode == Mode.OPEN) "没有可打开的链接" else "没有可保存的链接")
            finish()
            return
        }
        sendToApp(if (mode == Mode.OPEN) "open" else "save", url)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val mode = modeOf(intent)
        val url = extractUrl(intent)
        if (url == null) {
            finish()
        } else {
            sendToApp(if (mode == Mode.OPEN) "open" else "save", url)
        }
    }

    /** 经由哪个别名启动（component 是别名本身）；直接启动按保存处理。 */
    private fun modeOf(source: Intent): Mode =
        if (source.component?.className?.endsWith("ShareOpen") == true) Mode.OPEN else Mode.SAVE

    /** 分享文本里抓第一个 http(s) 链接；没有就返回 null。 */
    private fun extractUrl(intent: Intent): String? {
        if (intent.action != Intent.ACTION_SEND) return null
        val text = intent.getStringExtra(Intent.EXTRA_TEXT) ?: return null
        return Regex("https?://\\S+").find(text)?.value?.trimEnd(',', '，', ')', '）')
            ?.takeIf { it.isNotBlank() }
    }

    /**
     * 组 `virgo://reading/<action>?url=…` 深链并拉起主界面（singleTask：冷启动
     * 与已在前台都会走到 deep-link 插件的 on_open_url，Rust 侧
     * `reading::handle_share_open` 接住）。保存模式先给一条反馈 toast。
     * 分享壳立即收尾，不挡视线。
     */
    private fun sendToApp(action: String, url: String) {
        if (action == "save") toast("已保存到 Virgo")
        val link = Uri.parse("virgo://reading/$action")
            .buildUpon()
            .appendQueryParameter("url", url)
            .build()
        val main = Intent(Intent.ACTION_VIEW, link)
            .setClassName(packageName, "$packageName.MainActivity")
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        try {
            startActivity(main)
        } catch (error: Exception) {
            Log.w(TAG, "share to app failed", error)
            toast("打开失败：${error.message?.take(120) ?: error.javaClass.simpleName}")
        }
        finish()
    }

    private fun toast(message: String) {
        Toast.makeText(this, message, Toast.LENGTH_LONG).show()
    }
}
