<p align="center">
  <img src="accounts/public/takt-192.png" alt="Takt logo" width="96">
</p>

<h1 align="center">Takt</h1>
<p align="center"><strong>A lightweight place for friends to talk, play and hang out.</strong></p>
<p align="center">Windows · Android · Web &nbsp; | &nbsp; Development alpha &nbsp; | &nbsp; <a href="LICENSE">MIT</a></p>

<p align="center">
  <a href="https://github.com/psyv27/Takt/releases/latest"><strong>Latest release</strong></a> &nbsp;·&nbsp;
  <a href="https://92.5.16.202/"><strong>Open Takt in your browser</strong></a> &nbsp;·&nbsp;
  <a href="https://github.com/psyv27/Takt/actions">Build history</a>
</p>

## Download

**Current tested release:** [Build 23](https://github.com/psyv27/Takt/releases/tag/build-23-3e9d367d).

| Platform | Download | Getting started |
| :--- | :--- | :--- |
| Windows 10/11 · x64 | [Takt for Windows ↓](https://github.com/psyv27/Takt/releases/latest/download/Takt-Windows-x64.exe) | Save and run the portable EXE. No installer or background service is required. A trusted TLS 1.3 connection is required. |
| Android 10+ | [Takt for Android ↓](https://github.com/psyv27/Takt/releases/latest/download/Takt-Android.apk) | Open the APK and review the Android installation prompt. Downloads are APKs, not Play Store releases. |
| Web · supported browsers | [Open Takt ↗](https://92.5.16.202/) | Open the site and sign in. No download is required; you can use your browser's home-screen option where supported. |

[All releases](https://github.com/psyv27/Takt/releases) · [SHA-256 checksums](https://github.com/psyv27/Takt/releases/latest/download/SHA256SUMS.txt) · [License and notices](THIRD_PARTY_NOTICES.md)

> Share this page or the web link with friends. Public release assets can be downloaded without a GitHub account. Use the EXE or APK under **Assets**; the GitHub source archives are not installers.

The Windows EXE is unsigned. Check the Android signing note in the release before installing or updating: the current preview build uses a temporary signing key, so updates may require uninstalling the previous APK first. This clears local app data; server-side account data is retained.

### Start in three steps

1. Open Takt on the platform you prefer. The built-in pilot server is already selected, so you do not need to type an address.
2. Register or sign in with your own username and password. Find a friend by exact `@username`, accept a friend request or join a community using an invitation from its organizer.
3. Open a text channel or a direct message. To talk, join a voice channel and explicitly enable your microphone. To watch a shared camera or screen, choose the stream.

Invite links and credentials are private. Never post them in a public issue. If you use a different Takt server, select **Other server** on the sign-in screen and use only its trusted HTTPS origin. Do not bypass certificate warnings or use the same password on untrusted servers.

## What you can do

| Feature | Current alpha |
| :--- | :--- |
| **Communities** | Text channels, invite-based membership, real room names and authorized room search. Opening a voice room does not automatically join it. |
| **Friends & direct messages** | Exact username lookup, explicit mutual contacts, requests and blocks, profile names and small local avatars, durable participant-scoped DM history. |
| **Group voice** | Compatible Windows, Android and Web clients share authenticated voice rooms. Up to 16 kHz mono in negotiated wideband mode, per-participant volume, mute and available device selection. |
| **Camera & screen sharing** | Explicit start/stop and stream selection; adaptive JPEG motion profiles up to 12 FPS and a readable screen profile up to 720p. Actual quality varies with the device, source, network and viewer count. This is not a smooth high-frame-rate game broadcast. |
| **Attended screen assistance** | A consenting Windows host can offer bounded mouse and keyboard input during an eligible single-display share. Named approval and separate local activation are required. Pointer guidance is a distinct overlay, not OS input. |
| **Windows gaming mode** | Auto / On / Off adjusts Takt's optional drawing and adaptive capture work. The main window includes measured application RAM and network payload rates. It does not change system-wide game policy. |

Group voice, visual media and attended input are development features. Android and Web voice stops when the app or page leaves the foreground. Video frame rates are ceilings, not guarantees. Actual Windows physical input has not yet been verified on a normal local desktop; hosted CI refused safely when the synthetic target was ineligible. No unattended access, administrator input, drag or system shortcuts.

### Privacy and limits

- **Not end-to-end encrypted.** HTTPS/WSS protects traffic in transit; the Accounts server can access readable messages and live media. Direct-message history is participant-scoped in the application.
- Joining starts with the microphone muted. Camera, screen capture and attended input require explicit user actions. End calls and sharing when you finish.
- The pilot runs on a small shared server with bounded message retention, simultaneous sessions and media bandwidth. See [social limits](SOCIAL.md) and [quality profiles](QUALITY-ALPHA.md). New unique DMs are rejected at the quota rather than silently deleting old history.
- Audio routing, high-detail capture and other device behavior depend on the operating system. Some real-device paths still require acceptance testing.

## License

Takt project-original code is available under the [MIT license](LICENSE). Third-party components retain their own licenses and copyright notices; see [third-party notices](THIRD_PARTY_NOTICES.md) and the [license files](LICENSES/). Keep these notices with any redistributed binaries.

## Development status

[Build 23 release and checksums](https://github.com/psyv27/Takt/releases/tag/build-23-3e9d367d) · [Verified release workflow](https://github.com/psyv27/Takt/actions/runs/51808673436)

This is a preview for a small group of testers, not a production service or a replacement for a security-audited messenger. Automated tests and synthetic browser/native protocol checks passed for Build 23. Physical Windows attended input, physical Android media and additional hardware combinations remain acceptance tests. New features are paused at this release; reproducible bugs and usability feedback are welcome.

<details>
<summary><strong>Project architecture and documentation</strong></summary>

- Windows x64 client: Rust and Win32/WinHTTP.
- Android client: Java and native Android components.
- Web client and Accounts service: JavaScript, Node.js and SQLite.
- Legacy private-room relay: retained for compatible older clients, but no longer exposed in the main Windows interface.
- [Community chat](COMMUNITY-CHAT.md) · [Friends and private messages](SOCIAL.md) · [Group voice](GROUP-VOICE.md)
- [Visual media](MEDIA-ALPHA.md) · [Quality profiles and shared resource limits](QUALITY-ALPHA.md) · [Attended desktop assistance](DESKTOP-ASSISTANCE.md)
- [Test report](TEST-REPORT.md) · [Accounts service](deploy/ACCOUNTS.md) · [HTTPS pilot](deploy/ACCOUNTS-PUBLIC.md) · [Relay](deploy/RELAY.md)

</details>

## Build from source

Use the repository's locked dependencies. Do not use the live pilot's accounts, secrets or database as test fixtures.

### Windows x64

Install a stable Rust toolchain with the Windows linker and SDK. From the root:

```powershell
cargo fetch --locked
cargo test --locked --release -- --test-threads=1
cargo build --locked --release --bin takt
```

The portable binary is `target/release/takt.exe`.

### Android

Open [android/](android/) as a Gradle project. Use JDK 17, Gradle 8.9 and Android SDK platform 35. The [Android build guide](android/README.md) includes local debug APK instructions.

### Accounts and relay

The Accounts service uses Node.js 24.15+, SQLite and Argon2id. For local tests it binds to loopback by default; public mode is explicit. Follow the [Accounts guide](deploy/ACCOUNTS.md) for local setup and backup guidance. The legacy relay remains a separate service.

```sh
npm ci --prefix accounts --ignore-scripts --omit=optional
node --test accounts/*.test.mjs integration/*.test.mjs
cargo test --locked --bin takt-relay
cargo build --locked --release --bin takt-relay
```

On Windows, `./scripts/verify.ps1 -RequireClientBuild` also checks the server and offline Rust build with cached dependencies. Use disposable synthetic identities and separate local certificates for testing, never production credentials. Native hardware tests are separate.

## Releases and feedback

The [GitHub Actions release workflow](.github/workflows/releases.yml) builds both clients and tests the Accounts service on code pushes to `main` and `feature/accounts-v1`. The development CI branch does not publish. A successful release includes the EXE, APK and SHA-256 checksum file. Build 23 is the existing tested release; merging its source and improving this README does not create a duplicate download.

Send reproducible issues with your OS or browser, release tag, expected behavior and the actual result. Do not include passwords, session tokens, private messages, account data, invitation codes or real screens containing personal details in a report. Please arrange a private channel with the maintainer for security issues.

<details>
<summary><strong>Android release signing (maintainers)</strong></summary>

Configure all four existing GitHub Actions secrets together for a consistent Android update signature. Keep a secure backup of the signing key outside the repository:

- `TAKT_ANDROID_KEYSTORE_BASE64`
- `TAKT_ANDROID_KEY_ALIAS`
- `TAKT_ANDROID_STORE_PASSWORD`
- `TAKT_ANDROID_KEY_PASSWORD`

Without them, each release uses a temporary preview key. Partial configuration fails signing. Release APKs trust system certificate authorities; use a separate debug build for tests with a user-installed CA.

</details>
