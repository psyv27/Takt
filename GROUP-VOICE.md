# Group voice alpha

This development build adds account-authenticated community voice channels. It is separate from the original two-person TKR2 private rooms. The integrated candidate keeps the call active while browsing text channels in the same community, with a persistent visible call bar. Switching communities or joining a different voice channel terminates the old call. Physical device acceptance remains required. It must be tested with a compatible Accounts server before it is used by pilot users.

## Join a voice channel

- On Windows the app opens the account sign-in first. Android also opens sign-in. Enter your login or register on the selected trusted Accounts server, choose a community you actually belong to, then select its voice channel.
- Join the channel with your microphone **off**. The roster displays the people connected to that channel and their microphone state. Use the call bar to mute or leave while browsing text channels, or return to the voice roster without starting a new call. Click the microphone button explicitly to speak; on Android approve the system microphone permission only if you want to use it. Denying permission keeps you muted.
- Leaving, changing channels, signing out, losing the session, closing the Windows call window or leaving the Android foreground must stop microphone capture and clear the audio buffers. The Android alpha is foreground-only; it does not run a background call service.
- Windows can still use the optional legacy private-room tool without an account. It retains the original invitation and organizer-key protocol. Do not mix account voice credentials with private-room keys.

## Audio and limits

Voice is narrowband, mono G.711 μ-law at 8 kHz, 320 samples per 40 ms packet (64 kbit/s of speech payload before transport overhead). The server forwards packets without mixing or transcoding; clients mix the active speakers into a single playback stream. Stale or congested audio is dropped instead of growing queues. The initial pilot allows up to eight participants in one voice channel and sixteen concurrently across the server, with one connection per account. Group voice uses TCP 443 and the same trusted HTTPS service as Accounts; TCP head-of-line delays and narrowband quality are alpha limitations. A later codec/version may improve quality.

Use headphones for the alpha. Hardware echo cancellation, device switching, noise suppression, Opus/wideband, background Android calls, screen sharing and remote control are not part of this milestone. Real multi-device audio remains a separate acceptance test from synthetic frames.

## Security and privacy

The media transport is a WebSocket protected by TLS 1.3 with normal certificate and server identity checks. The HTTPS Accounts API issues a single-use, short-lived ticket only for an authenticated, enabled account that is an actual member of the selected voice channel's community. The token is scoped to that account session, community and channel; it is transmitted in a header, never a URL. The long-lived account cookie is not transferred to the audio connection.

The server admits only one connection per account, assigns each connection a new stream identifier and labels each forwarded frame with the authenticated sender. The global owner can manage community metadata but cannot silently join a channel without actual membership. Sending while muted is disallowed. Membership removal, channel/community deletion, disabling accounts, sign-out and session revocation remove affected connections from the forwarding set immediately; periodic checks also enforce idle/absolute expiry. The server does not save voice frames or record calls. Audio is protected in transit against network eavesdropping, **not end-to-end encrypted**: the server necessarily processes the relayed packets. The existing text history is also readable by the Accounts server.

Do not disable TLS validation, install a test CA for a real public deployment, send tickets or passwords through chat, or use production owner credentials for tests.

## Test and stage

Install the pinned Accounts dependencies from its lockfile at the Accounts package directory before testing. See the existing [Accounts operator guide](deploy/ACCOUNTS.md) for private setup. Use a disposable owner-initialized test database, separate development TLS certificate, and loopback or a dedicated staging host. Never overwrite the live pilot, its account database, or its existing TKR2 relay for a development test.

From a checked-out candidate, use Node 24.15+ and run:

~~~sh
npm ci --prefix accounts --ignore-scripts --omit=optional
node --test accounts/*.test.mjs integration/*.test.mjs
~~~

Run the Windows Rust tests and release build as documented in [README.md](README.md), including the no-network startup and voice controls. Build Android with its pinned Gradle/JDK/SDK configuration and execute its JVM tests, release assembly, lint and signature verification. The voice contract integration test uses synthetic encoded packets with a loopback HTTPS test server and disposable identities: it does not capture any microphone. The optional [Android JVM loopback smoke](android/qa/voice-smoke/README.md) uses the actual Java client. The development CI branch also runs the native WinHTTP wire smoke on a disposable GitHub-hosted Windows runner with an ephemeral loopback CA installed and removed only there; never run that trust-store script on a personal machine.

Before public deployment, test actual audio with three accounts in one channel across Windows and Android on separate networks: join muted, grant or deny microphone permission, speak one at a time and simultaneously, change channels, mute, sign out and verify the removed user stops receiving audio. Check another channel cannot listen, verify normal text chat remains accessible, exercise connection loss, and confirm devices stop capturing on exit. Check resource use on the 1 GB pilot with the configured connection limits. Publish the compatible clients only after the corresponding server version is verified on trusted TLS.
