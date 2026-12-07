package io.github.zidan44.mailcraft.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.zidan44.mailcraft.Mail

@Composable
internal fun ChatsScreen(mail: Mail) {
    val v = mail.view
    val transcript = v.transcript
    var query by rememberSaveable { mutableStateOf("") }
    Column(Modifier.fillMaxSize().padding(16.dp)) {
        TextButton(onClick = { mail.act("back") }) { Text("Back") }
        Text(transcript?.title ?: "Assistant chats", style = MaterialTheme.typography.titleLarge)
        v.assistant?.let { options -> AssistantControls(mail, options, transcript == null) }
        if (transcript == null) {
            OutlinedTextField(value = query, onValueChange = { query = it }, label = { Text("Search titles") }, singleLine = true)
            TextButton(onClick = { mail.act("chats", "query" to query) }) { Text("Search") }
        }
        var selected by rememberSaveable(transcript?.id) { mutableStateOf<Long?>(null) }
        if (transcript != null) {
            val owned = transcript.browsers.filter { it.run in mail.browsers.pages }
            owned.forEach { link ->
                TextButton(onClick = { selected = if (selected == link.run) null else link.run }) { Text("Browser: ${link.name}") }
            }
            val link = owned.firstOrNull { it.run == selected }
            val browser = link?.let { mail.browsers.pages[it.run] }
            if (browser != null) {
                key(browser) { androidx.compose.ui.viewinterop.AndroidView(factory = { browser }, modifier = Modifier.fillMaxWidth().height(300.dp)) }
            } else if (selected != null) {
                Text("This browser page has closed.")
            }
        }
        LazyColumn(Modifier.weight(1f)) {
            if (transcript == null) {
                if (v.chats.isEmpty()) item { Text("No chats found") }
                items(v.chats, key = { it.id }) { c ->
                    TextButton(onClick = { mail.act("openChat", "id" to c.id) }) { Text(c.title) }
                }
            } else {
                items(v.assistant?.storeRequests.orEmpty(), key = { it.call }) { request ->
                    Text(request.title)
                    Text(request.detail)
                    Row {
                        TextButton(onClick = { mail.act("decideStore", "call" to request.call, "approve" to false) }) { Text("Decline") }
                        TextButton(onClick = { mail.act("decideStore", "call" to request.call, "approve" to true) }) { Text("Approve") }
                    }
                }
                items(transcript.turns) { turn ->
                    Column(Modifier.padding(vertical = 8.dp)) {
                        Text(if (turn.user) "You" else "Assistant", style = MaterialTheme.typography.labelMedium)
                        Text(turn.text)
                    }
                }
            }
        }
        Row {
            TextButton(enabled = transcript?.older ?: v.previousChats, onClick = { mail.act("previousChats") }) { Text("Previous") }
            TextButton(enabled = transcript?.newer ?: v.nextChats, onClick = { mail.act("nextChats") }) { Text("Next") }
        }
    }
}
