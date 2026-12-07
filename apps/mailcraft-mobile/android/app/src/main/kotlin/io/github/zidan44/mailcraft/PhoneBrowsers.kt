package io.github.zidan44.mailcraft

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.view.ViewGroup
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.mutableStateMapOf
import androidx.webkit.ProfileStore
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.io.ByteArrayOutputStream
import java.util.UUID
import java.util.concurrent.Executor

/** The app's script WebViews each get a unique storage profile. No JavaScript bridge is installed.
 * Android's proxy setting covers every profile, so the Rust driver gives them one checked relay. */
class PhoneBrowsers(private val context: Context) {
    val pages = mutableStateMapOf<Long, WebView>()
    private val profiles = mutableMapOf<Long, String>()
    private val loads = mutableMapOf<Long, (Boolean) -> Unit>()
    private val main = Handler(Looper.getMainLooper())
    private val executor = Executor { main.post(it) }
    private val prefix = "mailcraft_script_"
    private var cleaned = false

    fun close(run: Long) {
        loads.remove(run)
        val view = pages.remove(run) ?: return
        view.stopLoading()
        (view.parent as? ViewGroup)?.removeView(view)
        view.destroy()
        profiles.remove(run)?.let { name -> runCatching { ProfileStore.getInstance().deleteProfile(name) } }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun create(run: Long): WebView {
        val store = ProfileStore.getInstance()
        if (!cleaned) {
            // Android may kill the process before its run-end notification.
            store.allProfileNames.filter { it.startsWith(prefix) }.forEach { store.deleteProfile(it) }
            cleaned = true
        }
        val profile = prefix + UUID.randomUUID().toString()
        val view = WebView(context)
        WebViewCompat.setProfile(view, profile)
        profiles[run] = profile
        pages[run] = view
        view.settings.apply {
            javaScriptEnabled = true
            javaScriptCanOpenWindowsAutomatically = false
            allowFileAccess = false
            allowContentAccess = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            setSupportMultipleWindows(false)
            setGeolocationEnabled(false)
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
                request.url.scheme != "https" || request.url.userInfo != null
            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                if (request.isForMainFrame) loads.remove(run)?.invoke(false)
            }
            override fun onPageFinished(view: WebView, url: String) { loads.remove(run)?.invoke(true) }
        }
        view.measure(exact(390), exact(600))
        view.layout(0, 0, 390, 600)
        return view
    }

    private fun exact(n: Int) = android.view.View.MeasureSpec.makeMeasureSpec(n, android.view.View.MeasureSpec.EXACTLY)

    fun perform(message: JSONObject, reply: (Boolean, Any) -> Unit) {
        val run = message.getLong("run")
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE) || !WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
            reply(false, JSONObject.NULL)
            return
        }
        try {
            val view = pages[run] ?: create(run)
            val port = message.getInt("proxyPort")
            val proxy = ProxyConfig.Builder().addProxyRule("http://127.0.0.1:$port").removeImplicitRules().build()
            ProxyController.getInstance().setProxyOverride(proxy, executor) {
                if (pages[run] === view) runCatching { action(run, view, message.getJSONObject("action"), reply) }
                    .onFailure { reply(false, JSONObject.NULL) }
            }
        } catch (_: RuntimeException) { reply(false, JSONObject.NULL) }
    }

    private fun action(run: Long, view: WebView, a: JSONObject, reply: (Boolean, Any) -> Unit) {
        val name = a.getString("action")
        val selector = JSONObject.quote(a.optString("selector"))
        val value = JSONObject.quote(a.optString("text"))
        when (name) {
            "navigate" -> {
                val url = a.getString("url")
                if (Uri.parse(url).scheme != "https") { reply(false, JSONObject.NULL); return }
                loads[run] = { ok -> reply(ok, JSONObject.NULL) }
                view.loadUrl(url)
            }
            "tabs" -> reply(true, JSONArray().put(JSONObject().put("id",run.toString()).put("url",view.url ?: "about:blank").put("title",view.title ?: "")))
            "screenshot" -> {
                val bitmap = Bitmap.createBitmap(view.width.coerceIn(1,1024), view.height.coerceIn(1,1024), Bitmap.Config.ARGB_8888)
                try {
                    view.draw(android.graphics.Canvas(bitmap))
                    val bytes = ByteArrayOutputStream()
                    if (bitmap.compress(Bitmap.CompressFormat.PNG,100,bytes) && bytes.size()<=3*1024*1024)
                        reply(true, Base64.encodeToString(bytes.toByteArray(),Base64.NO_WRAP))
                    else reply(false,JSONObject.NULL)
                } finally { bitmap.recycle() }
            }
            "evaluate", "click", "type", "wait_for" -> {
                val expression = when(name) {
                    "evaluate" -> a.getString("expression")
                    "click" -> "(()=>{const e=document.querySelector($selector);if(!e)throw Error();e.click();return null})()"
                    "type" -> "(()=>{const e=document.querySelector($selector);if(!e||e.disabled||e.readOnly||!(e.isContentEditable||e.matches('input,textarea')))throw Error();e.focus();if(!document.execCommand('insertText',false,$value))throw Error();return null})()"
                    else -> "Boolean(document.querySelector($selector))"
                }
                view.evaluateJavascript("(()=>{try{const v=($expression);if(v && typeof v.then==='function')return {ok:false};return {ok:true,value:v===undefined?null:v}}catch(e){return {ok:false}}})()") { raw ->
                    if (pages[run] !== view) return@evaluateJavascript
                    val result = runCatching { JSONTokener(raw).nextValue() as? JSONObject }.getOrNull()
                    if (result?.optBoolean("ok") != true) reply(false,JSONObject.NULL)
                    else if (name == "wait_for" && result.opt("value") == false) {
                        main.postDelayed({ if (pages[run] === view) action(run,view,a,reply) },100)
                    } else reply(true, if (name=="wait_for") JSONObject.NULL else result.opt("value") ?: JSONObject.NULL)
                }
            }
            else -> reply(false, JSONObject.NULL)
        }
    }
}
