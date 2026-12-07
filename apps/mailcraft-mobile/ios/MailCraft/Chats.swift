import SwiftUI

struct ChatsView: View {
    @ObservedObject var mail: Mail
    @State private var query = ""
    @State private var prompt = ""
    @State private var settings = false
    @State private var scriptSheet = false
    @State private var profile = ""

    var body: some View {
        let transcript = mail.view.transcript
        List {
            if let options = mail.view.assistant {
                Section {
                    Button("Assistant settings") { settings = true }
                    if !options.profiles.isEmpty {
                        Picker("Model", selection: $profile) {
                            Text("Default model").tag("")
                            ForEach(options.profiles) { Text($0.name).tag($0.id) }
                        }
                        TextField(transcript == nil ? "Start a new chat" : "Reply", text: $prompt, axis: .vertical)
                        Button("Send message") { mail.act("sendChat", ["text":prompt, "profile":profile]) }
                            .disabled(prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        Button("Saved scripts") { scriptSheet = true }
                        if options.busy { Button("Stop reply") { mail.act("stopChat") } }
                        if let error = options.error { Text(error).foregroundStyle(.secondary) }
                    }
                }
            }
            if let requests=mail.view.assistant?.storeRequests {
                ForEach(requests){ request in
                    VStack(alignment:.leading) {
                        Text(request.title)
                        if !request.detail.isEmpty { Text(request.detail).font(.caption) }
                        HStack {
                            Button("Decline"){mail.act("decideStore",["call":request.call,"approve":false])}
                            Button("Approve"){mail.act("decideStore",["call":request.call,"approve":true])}
                        }.buttonStyle(.borderless)
                    }
                }
            }
            if let transcript {
                ChatBrowserPages(browsers: mail.browsers, links: transcript.browsers).id(transcript.id)
                ForEach(Array(transcript.turns.enumerated()), id: \.offset) { _, turn in
                    VStack(alignment: .leading) {
                        Text(turn.user ? "You" : "Assistant").font(.caption)
                        Text(turn.text)
                    }
                }
            } else {
                TextField("Search titles", text: $query)
                    .submitLabel(.search)
                    .onSubmit { mail.act("chats", ["query": query]) }
                if mail.view.chats.isEmpty { Text("No chats found") }
                ForEach(mail.view.chats) { chat in
                    Button(chat.title) { mail.act("openChat", ["id": chat.id]) }
                }
            }
        }
        .onChange(of: mail.view.transcript?.turns.last(where: { $0.user })?.text) { _, sent in
            if sent == prompt { prompt = "" }
        }
        .sheet(isPresented: $settings) { AssistantSettingsView(mail: mail) }
        .sheet(isPresented: $scriptSheet) { AssistantScriptsView(mail: mail, profile:profile) }
        .navigationTitle(transcript?.title ?? "Assistant chats")
        .toolbar {
            ToolbarItemGroup(placement: .bottomBar) {
                Button("Previous") { mail.act("previousChats") }
                    .disabled(!(transcript?.older ?? mail.view.previousChats))
                Spacer()
                Button("Next") { mail.act("nextChats") }
                    .disabled(!(transcript?.newer ?? mail.view.nextChats))
            }
        }
    }
}

/// A page can remain alive when another conversation is selected. Resolve its native view
/// through the current transcript on every render, including after cancellation.
private struct ChatBrowserPages: View {
    @ObservedObject var browsers: PhoneBrowsers
    let links: [BrowserLink]
    @State private var selected: UInt64?

    var body: some View {
        let owned = links.filter { browsers.pages[$0.run] != nil }
        ForEach(owned) { link in
            Button("Browser: \(link.name)") { selected = selected == link.run ? nil : link.run }
        }
        if let selected {
            if owned.contains(where: { $0.run == selected }), let page = browsers.pages[selected] {
                BrowserSurface(page: page).id(selected).frame(height: 300)
            } else {
                Text("This browser page has closed.")
            }
        }
    }
}
