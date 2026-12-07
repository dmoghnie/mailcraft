import SwiftUI

struct AssistantSettingsView: View {
    @ObservedObject var mail: Mail
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var model = ""
    @State private var url = ""
    @State private var api = "openAi"
    @State private var key = ""
    @State private var scripts = false
    @State private var blocked = ""
    var body: some View {
        NavigationStack {
            Form {
                if let settings = mail.view.assistant {
                    Section("Models") {
                        ForEach(settings.profiles) { Text($0.name) }
                        TextField("Profile name", text:$name).accessibilityIdentifier("profileName")
                        Picker("API", selection:$api) {
                            Text("OpenAI-compatible").tag("openAi")
                            Text("Anthropic").tag("anthropic")
                            Text("Ollama").tag("ollama")
                        }
                        TextField("API address", text:$url).accessibilityIdentifier("modelAddress").textInputAutocapitalization(.never).keyboardType(.URL)
                        TextField("Model identifier", text:$model).accessibilityIdentifier("modelIdentifier").textInputAutocapitalization(.never)
                        SecureField("API key (optional)", text:$key)
                        Toggle("Allow scripts for this model", isOn:$scripts)
                        Button("Add model") {
                            mail.act("saveModel",["name":name,"api":api,"model":model,"url":url,"key":key,"scripts":scripts])
                        }.disabled(name.isEmpty || model.isEmpty || url.isEmpty)
                    }
                    if #available(iOS 26.0, *) {
                        Section {
                            Toggle("Use local agent storage",isOn:Binding(get:{settings.agentStore},set:{mail.act("iosStore",["on":$0])}))
                        }
                    }
                    Section("Approved scripts") {
                        Toggle("Allow public HTTPS",isOn:Binding(get:{settings.web},set:{mail.act("scriptWeb",["on":$0])}))
                        Toggle("Use phone browser",isOn:Binding(get:{settings.browser},set:{mail.act("scriptBrowser",["on":$0])}))
                        TextField("Blocked domains, comma separated",text:$blocked).textInputAutocapitalization(.never)
                        Button("Save blocked domains") { mail.act("scriptDomains",["hosts":blocked.split(separator:",").map { $0.trimmingCharacters(in:.whitespaces) }]) }
                    }
                    if let notice = mail.view.notice { Text(notice).foregroundStyle(.red) }
                }
            }
            .onAppear { blocked = mail.view.assistant?.blocked.joined(separator:", ") ?? "" }
            .onChange(of: mail.view.assistant?.profiles.count) { _,_ in key = ""; name = ""; model = ""; url = "" }
            .navigationTitle("Assistant settings")
            .toolbar { Button("Done") { dismiss() } }
        }
    }
}

struct AssistantScriptsView: View {
    @ObservedObject var mail: Mail
    let profile: String
    @Environment(\.dismiss) private var dismiss
    @State private var selected = ""
    @State private var parameters = "{}"
    @State private var name = ""
    @State private var about = ""
    @State private var code = ""
    @State private var problem = ""
    var body: some View {
        NavigationStack {
            Form {
                Section("Run with assistant") {
                    Picker("Saved script", selection:$selected) {
                        Text("Choose a script").tag("")
                        ForEach(mail.view.assistant?.scripts ?? []) { Text($0.name).tag($0.name) }
                    }
                    if let item = mail.view.assistant?.scripts.first(where: { $0.name == selected }) { Text(item.about) }
                    TextField("Parameters (JSON object)",text:$parameters,axis:.vertical).textInputAutocapitalization(.never)
                    Button("Ask to run script") {
                        guard let data = parameters.data(using:.utf8),
                              let params = (try? JSONSerialization.jsonObject(with:data)) as? [String:Any] else {
                            problem = "Enter a JSON object for the parameters"; return
                        }
                        mail.act("askScript",["name":selected,"params":params,"profile":profile])
                        dismiss()
                    }.disabled(selected.isEmpty)
                }
                Section("Approve a new script") {
                    TextField("Script name",text:$name).accessibilityIdentifier("scriptName").textInputAutocapitalization(.never)
                    TextField("Description",text:$about).accessibilityIdentifier("scriptDescription")
                    TextField("Rhai source",text:$code,axis:.vertical).accessibilityIdentifier("scriptSource").textInputAutocapitalization(.never).autocorrectionDisabled()
                    Button("Approve and save script") { mail.act("saveScript",["name":name,"about":about,"code":code]) }
                        .disabled(name.isEmpty || about.isEmpty || code.isEmpty)
                }
                if !problem.isEmpty { Text(problem).foregroundStyle(.red) }
                if let notice = mail.view.notice { Text(notice).foregroundStyle(.red) }
            }
            .onChange(of: mail.view.assistant?.scripts.count) { _,_ in selected = name; name = ""; about = ""; code = "" }
            .navigationTitle("Saved scripts")
            .toolbar { Button("Done") { dismiss() } }
        }
    }
}
