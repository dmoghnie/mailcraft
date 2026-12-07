package io.github.zidan44.mailcraft.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import io.github.zidan44.mailcraft.AssistantOptions
import io.github.zidan44.mailcraft.Mail
import org.json.JSONArray
import org.json.JSONObject

@Composable
internal fun AssistantControls(mail: Mail, options: AssistantOptions, new: Boolean) {
    var sheet by rememberSaveable { mutableStateOf("") }
    var prompt by rememberSaveable { mutableStateOf("") }
    var profile by rememberSaveable { mutableStateOf("") }
    Row {
        TextButton(onClick = { sheet = "settings" }) { Text("Assistant settings") }
        if (options.profiles.isNotEmpty()) TextButton(onClick = { sheet = "scripts" }) { Text("Saved scripts") }
    }
    if (options.profiles.isNotEmpty()) {
        Choice("Model", profile, listOf("" to "Default model") + options.profiles.map { it.id to it.title }) { profile = it }
        OutlinedTextField(prompt, { prompt = it }, label = { Text(if (new) "Start a new chat" else "Reply") })
        Row {
            TextButton(onClick = { mail.act("sendChat","text" to prompt,"profile" to profile) },enabled=prompt.isNotBlank()) { Text("Send message") }
            if (options.busy) TextButton(onClick = { mail.act("stopChat") }) { Text("Stop reply") }
        }
        val sent = mail.view.transcript?.turns?.lastOrNull { it.user }?.text
        LaunchedEffect(sent) { if (sent == prompt) prompt = "" }
        options.error?.let { Text(it) }
    }
    when (sheet) {
        "settings" -> Settings(mail,options) { sheet = "" }
        "scripts" -> Scripts(mail,options,profile) { sheet = "" }
    }
}

@Composable
private fun Choice(label:String, selected:String, items:List<Pair<String,String>>, choose:(String)->Unit) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        TextButton(onClick={expanded=true}) { Text("$label · " + (items.firstOrNull { it.first == selected }?.second ?: "Choose")) }
        DropdownMenu(expanded=expanded,onDismissRequest={expanded=false}) {
            items.forEach { (id,title) -> DropdownMenuItem(text={Text(title)},onClick={choose(id);expanded=false}) }
        }
    }
}

@Composable
private fun SettingSwitch(label:String, value:Boolean, changed:(Boolean)->Unit) {
    Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.SpaceBetween) {
        Text(label,Modifier.weight(1f))
        Switch(checked=value,onCheckedChange=changed)
    }
}

@Composable
private fun Settings(mail:Mail, opts:AssistantOptions, close:()->Unit) {
    var name by rememberSaveable { mutableStateOf("") }
    var api by rememberSaveable { mutableStateOf("openAi") }
    var url by rememberSaveable { mutableStateOf("") }
    var model by rememberSaveable { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var scripts by rememberSaveable { mutableStateOf(false) }
    var blocked by rememberSaveable { mutableStateOf(opts.blocked.joinToString(", ")) }
    var waiting by remember { mutableStateOf(false) }
    LaunchedEffect(opts.profiles.size) { if (waiting) { name=""; url=""; model=""; secret=""; waiting=false } }
    AlertDialog(onDismissRequest=close,title={Text("Assistant settings")},confirmButton={TextButton(onClick=close){Text("Done")}},text={
        Column(Modifier.verticalScroll(rememberScrollState()),verticalArrangement=Arrangement.spacedBy(8.dp)) {
            opts.profiles.forEach { Text(it.title) }
            OutlinedTextField(name,{name=it},label={Text("Profile name")})
            Choice("API",api,listOf("openAi" to "OpenAI-compatible","anthropic" to "Anthropic","ollama" to "Ollama")) { api=it }
            OutlinedTextField(url,{url=it},label={Text("API address")})
            OutlinedTextField(model,{model=it},label={Text("Model identifier")})
            OutlinedTextField(secret,{secret=it},label={Text("API key (optional)")},visualTransformation=PasswordVisualTransformation(),singleLine=true)
            SettingSwitch("Allow scripts for this model",scripts) { scripts=it }
            Button(onClick={waiting=true; mail.act("saveModel","name" to name,"api" to api,"url" to url,"model" to model,"key" to secret,"scripts" to scripts)},
                enabled=name.isNotBlank() && model.isNotBlank() && url.isNotBlank()) { Text("Add model") }
            if (mail.agentStore.available) SettingSwitch("Use local agent storage", opts.agentStore) { mail.agentStorage(it) }
            SettingSwitch("Allow public HTTPS",opts.web) { mail.act("scriptWeb","on" to it) }
            SettingSwitch("Use phone browser",opts.browser) { mail.act("scriptBrowser","on" to it) }
            OutlinedTextField(blocked,{blocked=it},label={Text("Blocked domains, comma separated")})
            TextButton(onClick={mail.act("scriptDomains","hosts" to JSONArray(blocked.split(",").map(String::trim).filter(String::isNotEmpty)))}) { Text("Save blocked domains") }
            mail.view.notice?.let { Text(it) }
        }
    })
}

@Composable
private fun Scripts(mail:Mail, opts:AssistantOptions, profile:String, close:()->Unit) {
    var selected by rememberSaveable { mutableStateOf("") }
    var params by rememberSaveable { mutableStateOf("{}") }
    var name by rememberSaveable { mutableStateOf("") }
    var about by rememberSaveable { mutableStateOf("") }
    var source by rememberSaveable { mutableStateOf("") }
    var error by rememberSaveable { mutableStateOf("") }
    var waiting by remember { mutableStateOf(false) }
    LaunchedEffect(opts.scripts.size) { if(waiting) {selected=name;name="";about="";source="";waiting=false} }
    AlertDialog(onDismissRequest=close,title={Text("Saved scripts")},confirmButton={TextButton(onClick=close){Text("Done")}},text={
        Column(Modifier.verticalScroll(rememberScrollState()),verticalArrangement=Arrangement.spacedBy(8.dp)) {
            Choice("Saved script",selected,opts.scripts.map{it.name to it.name}) { selected=it }
            opts.scripts.firstOrNull { it.name==selected }?.let { Text(it.about) }
            OutlinedTextField(params,{params=it},label={Text("Parameters (JSON object)")})
            Button(enabled=selected.isNotEmpty(),onClick={
                val args=runCatching{JSONObject(params)}.getOrNull()
                if(args==null) error="Enter a JSON object for the parameters"
                else {mail.act("askScript","name" to selected,"params" to args,"profile" to profile);close()}
            }) {Text("Ask to run script")}
            Text("Approve a new script",style=MaterialTheme.typography.titleMedium)
            OutlinedTextField(name,{name=it},label={Text("Script name")})
            OutlinedTextField(about,{about=it},label={Text("Description")})
            OutlinedTextField(source,{source=it},label={Text("Rhai source")})
            Button(enabled=name.isNotBlank() && about.isNotBlank() && source.isNotBlank(),onClick={waiting=true;mail.act("saveScript","name" to name,"about" to about,"code" to source)}) {Text("Approve and save script")}
            if(error.isNotBlank()) Text(error)
            mail.view.notice?.let {Text(it)}
        }
    })
}
