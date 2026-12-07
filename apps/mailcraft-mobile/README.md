# MailCraft on phones

The Android and iOS apps: one Rust core, two native shells. How the pieces fit is in
[the architecture](../../docs/architecture.md#the-phones-appsmailcraft-mobile); what they can't
do yet is in [known gaps](../../docs/gaps.md).

| Where | What |
|---|---|
| `../../crates/mobile` | The app core (Crux): screens, actions, the view model |
| `src/` | The native library: the core and the network on their own thread; JNI and C entry points |
| `android/` | The Android app: Kotlin, Jetpack Compose |
| `ios/` | The iOS app: SwiftUI |

## Android

Install the Android SDK and NDK, a JDK (17 or newer), Gradle 9.6, GNU make, Bison 3.8, Flex, Perl, Python 3, Git, zic and a PostgreSQL 17 initdb. Set `PG17_INITDB` to its executable if another version is on PATH. Install the Rust targets and cargo-ndk:

```bash
cargo install cargo-ndk
rustup target add aarch64-linux-android x86_64-linux-android
```

Then:

```bash
ANDROID_HOME=~/Android/Sdk apps/mailcraft-mobile/android/build.sh
adb install apps/mailcraft-mobile/android/app/build/outputs/apk/release/app-release.apk
```

The APK has the library for phones (arm64) and for the emulator (x86_64). A local build is
signed with the debug key.

## iOS

On a Mac with Xcode, Python 3 and [XcodeGen](https://github.com/yonaskolb/XcodeGen):

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
rustup toolchain install nightly --component rust-src
apps/mailcraft-mobile/ios/build.sh
open apps/mailcraft-mobile/ios/MailCraft.xcodeproj
```

Choose a signing team in Xcode to install on an iPhone. The included simulator library targets Apple silicon.

## Assistant sessions

Open **Assistant chats** to browse conversations stored on this phone. Search titles or move between pages of 20 conversations. Opening a conversation marks it read. Long conversations show 20 turns per page. In **Assistant settings**, add a model and its optional API key. Send a message from the list to start a chat or from a transcript to continue it. **Saved scripts** lets you inspect and approve new code, then ask the selected model to run the saved script by name. Public HTTPS and the phone browser each have their own permission.

The phone browser adapter creates a separate Android WebView profile or ephemeral iOS WKWebView data store for each script run. Android requires a WebView provider with multi-profile and proxy support. Closing or backgrounding the app closes its browser runs. The engine checks the script’s permissions and sends HTTPS traffic through a local proxy that enforces the domain and address policy.

On Android and iOS 26 or later, enable **Use local agent storage** in Assistant settings to give scripts access to the bundled `agent_storage` MCP server. A separate process owns the PostgreSQL database in the app’s private storage. Use `find_tools("scratch")` to discover operations. A session credential scopes scratch, memories, events and conversations. Approve proposed writes in the chat. Turning storage off keeps its data for the next time it is enabled.

The mobile builds pin the PostgreSQL engine and pgvector sources. Set `MAILCRAFT_ANDROID_STORE_CACHE` or `MAILCRAFT_IOS_STORE_CACHE` to choose a build drive. Building requires PostgreSQL 17 `initdb` (set `PG17_INITDB` to its path) and Bison 3. On iOS a headless Enhanced Security extension owns the database. Enable the `group.io.github.zidan44.MailCraft.agentstore` app group on both signing profiles. Earlier iOS versions keep the rest of the Assistant available.

On a disposable iOS 26 simulator, generate the hosted storage tests with `xcodegen generate --spec storage-tests.yml` from the iOS folder. Run the MailboxFixture test scheme. It verifies scoped scratch, direct and group delivery, vector ranking across a cold reopen, and deterministic ordering of tied vectors through the signed helper. On a disposable Android emulator, enable local agent storage in a debuggable build and run `python3 android/store/test_bridge.py --serial SERIAL --package PACKAGE --large-vectors` from this directory. Both suites create synthetic sessions and memories.

## The bridge

The shells call six functions, the same on both phones, with JSON text both ways:

| Call | Does |
|---|---|
| `start(dir, secrets, offset, zone)` | Opens the mail folder and starts; `secrets` is what the keystore kept |
| `send(action)` | The person's action: `{"type": "openFolder", "account": "a1", "folder": "INBOX"}` |
| `poll(timeoutMs)` | The next message, from a thread of the shell's own: `render` (the view model), `secret` / `forget` (a password for the keystore), `notice` |
| `view()` | The view model now |
| `zone(offset, zone)` | The phone's time zone changed |
| `background()` | The app left the screen: the data files are sealed, as the desktop seals them as it closes |

The actions are `Action` in `crates/mobile/src/lib.rs`; the view model is `ViewModel` in
`crates/mobile/src/view.rs`.
