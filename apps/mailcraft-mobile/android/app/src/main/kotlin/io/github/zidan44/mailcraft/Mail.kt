package io.github.zidan44.mailcraft

import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONArray
import org.json.JSONObject
import java.util.TimeZone

/** The core's view model (`crates/mobile/src/view.rs`), read from its JSON. */
data class View(
    val screen: String = "folders",
    val ready: Boolean = false,
    val accounts: List<Account> = emptyList(),
    val title: String = "",
    val messages: List<Row> = emptyList(),
    val total: Long = 0,
    val message: Message? = null,
    val compose: Compose? = null,
    val searching: String? = null,
    val adding: Boolean = false,
    val addingStep: String? = null,
    val canAddAnyway: Boolean = false,
    val notice: String? = null,
    val outgoing: Outgoing? = null,
    val assistant: AssistantOptions? = null,
    val chats: List<ChatHead> = emptyList(),
    val previousChats: Boolean = false,
    val nextChats: Boolean = false,
    val transcript: Transcript? = null,
    val senders: List<Sender> = emptyList(),
)

/** The message last sent, on its way (`crates/mobile/src/sending.rs`). */
data class Outgoing(val id: Long, val stage: String, val until: Long?, val error: String?)
data class Sender(val account: String, val from: String, val address: String, val name: String)

/** Initials on a colour of their own (`crates/mobile/src/avatar.rs`). */
data class AssistantOptions(val profiles: List<ChatHead>, val scripts: List<PhoneScript>, val busy: Boolean, val error: String?, val web: Boolean, val browser: Boolean, val blocked: List<String>, val agentStore: Boolean, val storeRequests: List<StoreRequest>)
data class StoreRequest(val call: String, val title: String, val detail: String)
data class PhoneScript(val name: String, val about: String)
data class ChatHead(val id: String, val title: String)
data class ChatTurn(val user: Boolean, val text: String)
data class BrowserLink(val run: Long, val name: String)
data class Transcript(val id: String, val browsers: List<BrowserLink>, val title: String, val turns: List<ChatTurn>, val older: Boolean, val newer: Boolean)

data class Avatar(val initials: String, val hue: Int)
data class Folder(
    val name: String, val path: String, val role: String, val unread: Long, val total: Long,
    val depth: Int, val parent: Boolean, val collapsed: Boolean, val open: Boolean,
)
data class Account(
    val id: String, val email: String, val name: String, val avatar: Avatar, val state: String, val error: String?,
    val unread: Long, val collapsed: Boolean, val folders: List<Folder>, val inboxPath: String?, val inboxOpen: Boolean,
)
data class Row(
    val key: String, val from: String, val subject: String, val preview: String, val date: Long,
    val unread: Boolean, val flagged: Boolean, val attachments: Boolean, val avatar: Avatar,
)
data class Message(val key: String, val from: String, val to: String, val cc: String, val subject: String, val date: Long, val text: String, val attachments: List<String>)
data class Compose(val id: Long, val account: String, val address: String, val from: String, val to: String, val cc: String, val subject: String, val body: String, val sending: Boolean, val error: String?)

private fun JSONObject.text(k: String): String = if (isNull(k)) "" else optString(k, "")
private fun JSONObject.avatar(): Avatar = optJSONObject("avatar").let { Avatar(it?.text("initials")?.ifEmpty { "?" } ?: "?", it?.optInt("hue") ?: 0) }
private fun JSONObject.textOrNull(k: String): String? = if (isNull(k)) null else optString(k).ifEmpty { null }
private fun <T> JSONArray?.each(f: (JSONObject) -> T): List<T> =
    if (this == null) emptyList() else (0 until length()).mapNotNull { optJSONObject(it)?.let(f) }

fun parseView(o: JSONObject): View = View(
    screen = o.text("screen").ifEmpty { "folders" },
    ready = o.optBoolean("ready"),
    accounts = o.optJSONArray("accounts").each { a ->
        Account(
            a.text("id"), a.text("email"), a.text("name"), a.avatar(), a.text("state"), a.textOrNull("error"),
            a.optLong("unread"), a.optBoolean("collapsed"),
            a.optJSONArray("folders").each {
                Folder(
                    it.text("name"), it.text("path"), it.text("role"), it.optLong("unread"), it.optLong("total"),
                    it.optInt("depth"), it.optBoolean("parent"), it.optBoolean("collapsed"), it.optBoolean("open"),
                )
            },
            a.textOrNull("inboxPath"), a.optBoolean("inboxOpen"),
        )
    },
    title = o.text("title"),
    messages = o.optJSONArray("messages").each {
        Row(
            it.text("key"), it.text("from"), it.text("subject"), it.text("preview"), it.optLong("date"),
            it.optBoolean("unread"), it.optBoolean("flagged"), it.optBoolean("attachments"), it.avatar(),
        )
    },
    total = o.optLong("total"),
    message = o.optJSONObject("message")?.let { m ->
        Message(
            m.text("key"), m.text("from"), m.text("to"), m.text("cc"), m.text("subject"), m.optLong("date"), m.text("text"),
            m.optJSONArray("attachments").each { it.text("name") },
        )
    },
    compose = o.optJSONObject("compose")?.let {
        Compose(it.optLong("id"), it.text("account"), it.text("address"), it.text("from"), it.text("to"), it.text("cc"), it.text("subject"), it.text("body"), it.optBoolean("sending"), it.textOrNull("error"))
    },
    searching = o.textOrNull("searching"),
    adding = o.optBoolean("adding"),
    addingStep = o.textOrNull("addingStep"),
    canAddAnyway = o.optBoolean("canAddAnyway"),
    notice = o.textOrNull("notice"),
    outgoing = o.optJSONObject("outgoing")?.let {
        Outgoing(it.optLong("id"), it.text("stage"), if (it.isNull("until")) null else it.optLong("until"), it.textOrNull("error"))
    },
    assistant = o.optJSONObject("assistant")?.let { a ->
        val blocked = a.optJSONArray("blocked") ?: JSONArray()
        AssistantOptions(a.optJSONArray("profiles").each { ChatHead(it.text("id"),it.text("name")) },
            a.optJSONArray("scripts").each { PhoneScript(it.text("name"),it.text("about")) },a.optBoolean("busy"),a.textOrNull("error"),
            a.optBoolean("web"),a.optBoolean("browser"),(0 until blocked.length()).map { blocked.optString(it) }, a.optBoolean("agentStore"),
            a.optJSONArray("storeRequests").each { StoreRequest(it.text("call"),it.text("title"),it.text("detail")) })
    },
    chats = o.optJSONArray("chats").each { ChatHead(it.text("id"), it.text("title")) },
    previousChats = o.optBoolean("previousChats"),
    nextChats = o.optBoolean("nextChats"),
    transcript = o.optJSONObject("transcript")?.let { t ->
        Transcript(t.text("id"), t.optJSONArray("browsers").each { BrowserLink(it.getLong("run"), it.text("name")) }, t.text("title"), t.optJSONArray("turns").each { ChatTurn(it.optBoolean("user"), it.text("text")) }, t.optBoolean("older"), t.optBoolean("newer"))
    },
    senders = o.optJSONArray("senders").each { Sender(it.text("account"), it.text("from"), it.text("address"), it.text("name")) },
)

/**
 * The app's one link to the core: starts it, sends the person's actions, and on a thread of its
 * own takes what comes back (the view to draw, passwords for the keystore).
 */
class Mail(context: Context) {
    var view by mutableStateOf(View())
        private set
    var problem by mutableStateOf<String?>(null)
        private set

    private var restoredAgentStore = false
    val agentStore = PhoneAgentStore(context.applicationContext)
    val browsers = PhoneBrowsers(context)
    private val secrets = Secrets(context)
    private val main = Handler(Looper.getMainLooper())

    init {
        // Certificates Mozilla's roots don't know are asked of Android's trust store; without it
        // (said in the log) they stay unknown, as before.
        Core.platform(context.applicationContext)
        val tz = TimeZone.getDefault()
        val said = Core.start(context.filesDir.resolve("mail").path, secrets.all(), tz.getOffset(System.currentTimeMillis()) / 1000, tz.id, context.applicationInfo.nativeLibraryDir, context.noBackupFilesDir.path)
        if (said.isNotEmpty()) {
            problem = said
        } else {
            Thread({ listen() }, "mailcraft-shell").apply { isDaemon = true }.start()
        }
    }

    private fun listen() {
        while (true) {
            val m = Core.poll(1000)
            if (m.isEmpty()) continue
            val o = runCatching { JSONObject(m) }.getOrNull() ?: continue
            when (o.optString("kind")) {
                "render" -> o.optJSONObject("view")?.let { v -> val parsed = parseView(v); main.post {
                    view = parsed
                    parsed.assistant?.let { options ->
                        if (!restoredAgentStore) {
                            restoredAgentStore = true
                            if (options.agentStore && agentStore.available) agentStorage(true)
                        }
                    }
                } }
                "browser" -> main.post {
                    browsers.perform(o) { ok, value ->
                        val reply = JSONObject().put("run", o.getLong("run")).put("id", o.getLong("id")).put("ok", ok).put("value", value)
                        val encoded = reply.toString()
                        val message = if (encoded.toByteArray().size <= 4 * 1024 * 1024) encoded else reply.put("ok",false).put("value",JSONObject.NULL).toString()
                        Core.send(message)
                    }
                }
                "closeBrowser" -> main.post { browsers.close(o.getLong("run")) }
                "secret" -> secrets.put(o.optString("entry"), o.optString("value"))
                "forget" -> secrets.remove(o.optString("entry"))
                "notice" -> o.optString("text").let { t -> main.post { problem = t } }
            }
        }
    }

    fun agentStorage(on: Boolean) {
        agentStore.configure(on) { result ->
            main.post {
                result.fold({ act("androidStore", "on" to on) },
                    { problem = "Could not prepare local agent storage" })
            }
        }
    }

    fun send(action: JSONObject) {
        val said = Core.send(action.toString())
        if (said.isNotEmpty()) problem = said
    }

    fun act(type: String, vararg fields: Pair<String, Any?>) {
        val o = JSONObject().put("type", type)
        for ((k, v) in fields) if (v != null) o.put(k, v)
        send(o)
    }

    fun timeZoneChanged() {
        val tz = TimeZone.getDefault()
        Core.zone(tz.getOffset(System.currentTimeMillis()) / 1000, tz.id)
    }

    fun dismiss() {
        problem = null
        act("dismissNotice")
    }
}
