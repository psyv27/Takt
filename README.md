# Takt

Takt is a small community chat app for Windows, Android and supported browsers. Sign in to your communities, use their text channels, and join account-authenticated group voice. The compatible visual-media alpha adds bounded camera and screen sharing. The current Windows home opens the account/community interface; the older two-person relay transport remains in the repository for compatibility. Each new client feature requires the corresponding tested Accounts service version.

## Download

| Platform | Latest build | Installation |
| --- | --- | --- |
| Windows 10 or 11, x64 | [Download Takt for Windows](https://github.com/psyv27/Takt/releases/latest/download/Takt-Windows-x64.exe) | Save the portable EXE and open it. No installer or background service is required. |
| Android 10 or later | [Download Takt for Android](https://github.com/psyv27/Takt/releases/latest/download/Takt-Android.apk) | Open the APK on your phone and review the Android installation prompt. |

[All releases](https://github.com/psyv27/Takt/releases) · [SHA-256 checksums](https://github.com/psyv27/Takt/releases/latest/download/SHA256SUMS.txt) · [Build history](https://github.com/psyv27/Takt/actions)

Sign in to GitHub with access to this private repository before downloading. Use the EXE or APK under **Assets**. The source archives contain code. The Windows binary is unsigned. Check the Android signing note on each release before updating. A different signing key can require a fresh install, which clears local app data.

## Choose how to connect

- **Community text chat on Windows, Android and Web:** the new clients select the Takt Accounts pilot at `https://92.5.16.202` by default. Sign in or register with your username and password; no server address is needed for the default. Ask your pilot organizer for a community invitation, join, then open a text channel. The app shows the latest 50 messages. TLS protects messages in transit. The server stores readable text.
- **Community voice (development alpha):** open a voice channel in a community you belong to and join with the microphone off. Enable it explicitly to speak. You can keep the call while reading and writing in the same community; the visible call controls remain available. Android and browser calls stop when the app or page leaves the foreground. Web voice uses the same authenticated room as Windows and Android on the compatible server. See [group voice and staging tests](GROUP-VOICE.md) and [negotiated quality profiles](QUALITY-ALPHA.md). This feature requires the matching Accounts server version.
- **Camera and screen sharing (development alpha):** select a voice channel in your community, then explicitly choose and start a camera or screen source. Other participants choose what to watch. A supported screen can receive consent-based pointer guidance in the owner's preview. This is bounded JPEG image streaming, not a smooth game broadcast. See [visual media and consent](MEDIA-ALPHA.md). A separate compatible [attended Windows desktop assistance](DESKTOP-ASSISTANCE.md) mode offers actual mouse and keyboard input after distinct named approval and local arm; it is not unattended access and changing the foreground app requires new local consent.
- **Community and room names:** search the community list or rooms already loaded in your selected authorized community by name. Text and voice rooms are labeled separately with their actual names. Opening a voice-room result displays the room; it does not join, enable a microphone, or start capture. This is local catalog search, not public discovery or message search.

Use **Other server** (`Другой сервер`) on the sign-in screen for a separate trusted HTTPS Accounts server, or **Takt server** (`Сервер Takt`) to switch back. The default works when the pilot Accounts service is running. The native release clients and supported browsers verify the server certificate and identity; do not use plaintext HTTP or bypass certificate errors. For private tests, use separate test credentials.

The Accounts address and the relay address serve different purposes. A relay alone cannot provide Android chat. Group voice requires a compatible staged Accounts server; the private relay alone does not provide it. The compatible visual-media alpha provides camera and screen image streaming and explicitly consented pointer guidance on supported platforms. The independent attended assistance mode is actual guarded input on an eligible Windows host, never on Android/Web hosts or without explicit local permission.

## Friends, profiles and direct messages

See [friends, profiles, avatars and direct messages](SOCIAL.md) for exact username lookup, explicit mutual contacts, scoped local avatar uploads, durable private message history, pilot storage limits and privacy. Direct messages are protected in transit by TLS, not end-to-end encrypted; only the two participants may read them through the app, and the server stores readable text.

## Shared community design

The Windows, Android and browser community interfaces use the approved Takt dark slate-and-violet visual language. The desktop layout has a community rail, separate text and voice channel groups, a central message pane, and a roster. The compact Windows view and mobile browsers adapt the layout to smaller screens; Android uses a focused channel catalogue and dedicated chat while keeping the active call controls visible.

On Windows, the main community interface includes Auto / On / Off game mode and application telemetry. Game mode adjusts Takt's optional redraw and adaptive visual-capture work; it does not change Windows system game-mode policy or disable attended-assistance safety checks. RAM is the current process working set. Network rates are measured Takt application payload bytes, not machine-wide traffic or TCP/TLS/IP overhead.

The mockup is a visual direction, not a promise of every depicted feature. Avatars currently use deterministic initials; Windows displays the active voice roster or identifies recent message authors, while Android and Web can show the community member list. The app does not invent user presence or unread counts. Image attachments, emoji reactions, message-content search, pins and general message notifications are not implemented by this theme change. The compatible server enables group voice in the native Windows and Android clients and supported browsers. The sound settings select available input/output devices; select a remote participant to adjust local volume (0–200%) or mute them without affecting other listeners. Actual device routing depends on the operating system and browser. Screenshots for design review use isolated synthetic accounts and messages; actual Android handset layout and hardware audio still require acceptance testing.

## Legacy private-room compatibility (older builds)

The current Windows community interface no longer exposes the old personal-room route. The legacy relay protocol and service are retained for compatible older builds; the following instructions apply only to those builds.
2. Join voice when you are ready. The microphone starts muted. Use **Ctrl + Alt + M** if the shortcut is available, or click the microphone button.
3. Leave voice to keep chatting, or leave the room to end the session. You will need a new invitation next time.

Use headphones to prevent feedback. Voice uses the default Windows devices and narrowband GSM audio. If the start of quiet words gets cut off, disable silence suppression. Private room messages stay in memory. The experimental encrypted transport has not had an independent audit. Avoid using the pilot for sensitive conversations.

## Build from source

### Windows x64

Install a stable Rust toolchain with the Windows linker and SDK. From the repository root, run:

```powershell
cargo fetch --locked
cargo test --locked --release -- --test-threads=1
cargo build --locked --release --bin takt
```

The portable client is written to `target/release/takt.exe`. The Accounts panel uses WinHTTP and needs system support for TLS 1.3 and a trusted server certificate. Windows systems without TLS 1.3 support cannot connect to the Accounts service; use a supported Windows version or trusted HTTPS browser instead.

### Android

Open [android/](android/) as a Gradle project. Use JDK 17, Gradle 8.9 and Android SDK platform 35. Follow the [Android build guide](android/README.md) for a local debug APK. The mobile browser version can also be installed from a trusted HTTPS origin using the browser's home-screen option.

### Servers and tests

The Accounts service uses Node.js 24.15 or later, SQLite and Argon2id. The owner is initialized interactively. Registration cannot create a global owner. The service listens on loopback by default. Public mode is explicit and separate from the private relay: see the [public HTTPS pilot guide](deploy/ACCOUNTS-PUBLIC.md). For a private phone test, select **Other server** and use USB forwarding or explicitly select a private network address with a matching certificate.

```sh
npm ci --prefix accounts --ignore-scripts --omit=optional
node --test accounts/*.test.mjs integration/*.test.mjs
cargo test --locked --bin takt-relay
cargo build --locked --release --bin takt-relay
```

On Windows, `./scripts/verify.ps1 -RequireClientBuild` runs the server tests and the offline Rust build with cached dependencies. Hardware tests and browser checks are separate. See [visual-media alpha and its tests](MEDIA-ALPHA.md), [test notes](TEST-REPORT.md), [community chat](COMMUNITY-CHAT.md), [Accounts deployment](deploy/ACCOUNTS.md), [phone setup](deploy/ANDROID.md) and [relay deployment](deploy/RELAY.md).

## Automatic releases

The [release workflow](.github/workflows/releases.yml) builds both clients and runs the Accounts tests on pushes to `feature/accounts-v1` and, once integrated, `main`. Publication requires all three jobs to pass. Each release identifies its commit and includes the EXE, APK and a checksum file. Only the publishing job has write access to repository contents.

For consistent Android updates, configure all four GitHub Actions secrets below. Keep a secure backup of the signing key outside the repository.

| Secret | Value |
| --- | --- |
| `TAKT_ANDROID_KEYSTORE_BASE64` | Base64-encoded signing keystore |
| `TAKT_ANDROID_KEY_ALIAS` | Alias of the private signing key |
| `TAKT_ANDROID_STORE_PASSWORD` | Keystore password |
| `TAKT_ANDROID_KEY_PASSWORD` | Key password |

With no signing secrets, each run generates a temporary preview key and labels the release accordingly. Partial configuration fails the signing step. Release APKs trust system certificate authorities. Use a separate debug build for tests with a user-installed CA.
