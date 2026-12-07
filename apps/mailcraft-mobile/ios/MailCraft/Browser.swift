import Foundation
import Network
import SwiftUI
import WebKit

/// Each run keeps one nonpersistent website data store and its own page.
/// All HTTPS loads, including redirects and subresources, use the core's checked relay.
@MainActor
final class PhoneBrowsers: ObservableObject {
    @Published private(set) var pages: [UInt64: BrowserPage] = [:]

    func close(_ run: UInt64) {
        let page = pages.removeValue(forKey: run)
        page?.close()
    }

    func perform(_ message: [String: Any], completion: @escaping (Bool, Any) -> Void) {
        guard let run = message["run"] as? UInt64, let port = message["proxyPort"] as? UInt16,
              let action = message["action"] as? [String: Any], let name = action["action"] as? String,
              let endpoint = NWEndpoint.Port(rawValue: port) else { completion(false, NSNull()); return }
        let page: BrowserPage
        if let existing = pages[run] { page = existing } else {
            var relay = ProxyConfiguration(httpCONNECTProxy: .hostPort(host: "127.0.0.1", port: endpoint))
            relay.allowFailover = false
            let config = WKWebViewConfiguration()
            config.websiteDataStore = .nonPersistent()
            config.websiteDataStore.proxyConfigurations = [relay]
            config.preferences.javaScriptCanOpenWindowsAutomatically = false
            page = BrowserPage(config)
            pages[run] = page
        }
        page.perform(name, action: action, run: run) { [weak self, weak page] ok, value in
            guard let self, let page, self.pages[run] === page else { return }
            completion(ok, value)
        }
    }
}

@MainActor
final class BrowserPage: NSObject, WKNavigationDelegate {
    let web: WKWebView
    private var loaded: ((Bool, Any) -> Void)?
    private var pendingNavigation: WKNavigation?
    private var closed = false

    init(_ config: WKWebViewConfiguration) {
        web = WKWebView(frame: CGRect(x: 0, y: 0, width: 390, height: 600), configuration: config)
        super.init()
        web.navigationDelegate = self
    }

    func close() {
        closed = true
        loaded = nil
        pendingNavigation = nil
        web.stopLoading()
        web.navigationDelegate = nil
        web.removeFromSuperview()
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let url = action.request.url
        let allow = !closed && action.targetFrame != nil && url?.scheme?.lowercased() == "https" && url?.user == nil && url?.password == nil
        decisionHandler(allow ? .allow : .cancel)
        if !allow && action.targetFrame?.isMainFrame == true { finish(false) }
    }

    private func finish(_ ok: Bool) {
        let completion = loaded
        loaded = nil
        pendingNavigation = nil
        completion?(ok, NSNull())
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if let navigation, navigation === pendingNavigation { finish(true) }
    }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        if let navigation, navigation === pendingNavigation { finish(false) }
    }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        if let navigation, navigation === pendingNavigation { finish(false) }
    }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { finish(false) }

    func perform(_ name: String, action: [String: Any], run: UInt64, completion: @escaping (Bool, Any) -> Void) {
        switch name {
        case "navigate":
            guard let raw = action["url"] as? String, let url = URL(string: raw), url.scheme?.lowercased() == "https" else { completion(false, NSNull()); return }
            loaded = completion
            pendingNavigation = web.load(URLRequest(url: url))
            if pendingNavigation == nil { finish(false) }
        case "tabs":
            completion(true, [["id":String(run), "title":web.title ?? "", "url":web.url?.absoluteString ?? "about:blank"]])
        case "screenshot":
            let config = WKSnapshotConfiguration()
            config.snapshotWidth = 390
            web.takeSnapshot(with: config) { image, _ in
                guard let data = image?.pngData(), data.count <= 3 * 1024 * 1024 else { completion(false, NSNull()); return }
                completion(true, data.base64EncodedString())
            }
        case "evaluate":
            guard let expression = action["expression"] as? String else { completion(false, NSNull()); return }
            web.evaluateJavaScript(expression) { result, error in completion(error == nil, result ?? NSNull()) }
        case "click", "type", "wait_for":
            guard let selector = action["selector"] as? String else { completion(false, NSNull()); return }
            interact(name, selector: selector, text: action["text"] as? String ?? "", completion: completion)
        default: completion(false, NSNull())
        }
    }

    private func interact(_ name: String, selector: String, text: String, completion: @escaping (Bool, Any) -> Void) {
        guard !closed else { return }
        let script = """
        const e = document.querySelector(selector);
        if (!e) return false;
        if (name === 'click') e.click();
        if (name === 'type') {
          if (e.disabled || e.readOnly || !(e.isContentEditable || e.matches('input,textarea'))) return false;
          e.focus();
          if (!document.execCommand('insertText', false, text)) return false;
        }
        return true;
        """
        web.callAsyncJavaScript(script, arguments: ["selector":selector,"name":name,"text":text], in: nil, in: .page) { [weak self] result in
            switch result {
            case .success(let value) where value as? Bool == true: completion(true, NSNull())
            case .success where name == "wait_for":
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in self?.interact(name, selector: selector, text: text, completion: completion) }
            default: completion(false, NSNull())
            }
        }
    }
}

struct BrowserSurface: UIViewRepresentable {
    let page: BrowserPage
    func makeUIView(context: Context) -> WKWebView { page.web }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
}
