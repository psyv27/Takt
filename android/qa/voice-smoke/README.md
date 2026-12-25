# Optional three-client voice smoke test

Run from a **combined Accounts group-voice + Android** checkout. This exercises the production Android Java `Api`, the same OkHttp TLS 1.3/WebSocket configuration used by `VoiceSession`, and a real Node Accounts server bound to a randomly selected IPv4 loopback port. Three generated test users exchange synthetic PCM samples. There is no connection to the default hosted Takt server, and no real audio device is opened.

Prerequisites: Python 3.8+, JDK 17+ (including `keytool`), Node 24.15+ and the repo's existing Android build dependencies. The Accounts test-certificate helper uses OpenSSL on Linux/macOS and PowerShell 7 on Windows.

1. Install the pinned server dependency in your **test checkout**: `npm ci --prefix accounts --ignore-scripts --omit=optional`.
2. Build the existing Android unit tests with Gradle 8.9: from `android/` run `gradle --no-daemon :app:testDebugUnitTest`. Set `ANDROID_HOME` to your SDK containing platform 35. The smoke runner reads JARs from the Gradle cache and checks their exact SHA-256. Alternatively `TAKT_QA_JARS` can point to a flat directory of those same four unmodified JARs; `TAKT_QA_ANDROID_JAR` can point to an existing Android 15 framework JAR in a test environment.
3. From the repo root run `python android/qa/voice-smoke/run.py` (or `python3`).

The runner compiles into a temporary directory, starts the server with an in-memory database, and trusts one ephemeral loopback certificate **only in its test JVM**. It never changes the OS trust store or application TLS logic. No passwords, tickets, media, or private keys are written to the repository. The server and temporary files are discarded at the end.

Expected: three account registrations, invitations, scoped voice tickets, three muted joins, one speaker heard by the other two, a second speaker heard by the first, both streams mixed at the third, no self-echo, independent local 200%/50% mixing and local mute for one participant without altering other listeners, same-community chat navigation and a real text send/read while the voice transmission continues, then mute acknowledgement and participant departure. A failed assertion or a handshake error exits nonzero. This is not a handset, radio-network, permission-dialog, actual Activity layout, or microphone/speaker test, and does not replace APK/lint or physical checks. It is not invoked by the normal CI build.

## Media smoke (camera, screen and visual pointer protocol)

From the same combined checkout with media server support, run `python android/qa/voice-smoke/run.py --media`. Two Android Java visual sessions and a simulated consenting desktop owner use real HTTPS tickets and strict TLS 1.3/WSS. A generated tiny color JPEG exercises subscription-gated camera and screen viewing, an explicit pointer request/allow, coordinate forwarding, revocation, and logout removal. No device camera, screen, microphone, keyboard, touch injection, or actual remote participant is used. The test does not launch Android MediaProjection or replace physical permission/notification/layout testing. It runs independently of the voice fixture with a new disposable database and JVM trust store.


## Quality / mixed-version smoke

Run `python android/qa/voice-smoke/run.py --quality` against a combined checkout with v2 media support. Uses production Java TLS, real versioned tickets, and generates a 6 kHz synthetic voice signal, legacy 1 kHz audio, and changing 1280×720 JPEG rectangles for at least six seconds. It checks actual receiver RMS, anti-aliasing at the legacy boundary, decoded frame identity/size, explicit compatibility profile visibility and stop. No microphone, camera, screen, account, or TLS trust outside the ephemeral local fixture is used. Handset camera throughput, audio routing, notification and screen lock still need physical testing.


## Desktop control controller smoke

Run `python android/qa/voice-smoke/run.py --control` on the combined v3 server/client checkout. The production Android Java controller uses a disposable TLS loopback and a fake consenting Windows host that *only records* scoped typed messages. The test checks separate request/approve/arm, stale-frame rejection, normalized move/click/scroll, one printable Unicode scalar, allowed navigation key, legacy visibility, revoke and canceled pending request. It never opens any hardware camera, screen or microphone; no OS input, clipboard or file transfer is used. Physical mobile UI/focus and Windows host safeguards need their separate tests.

Run `python android/qa/voice-smoke/run.py --control-fallback` against the **previous v1/v2 server** in a disposable combined checkout to verify genuine HTTP negotiation fallback and normal WSS without desktop control.

### Social loopback

After installing the pinned Accounts dependencies and verified JVM jars as above, python android/qa/voice-smoke/run.py --social exercises the real Android Api TLS request path with three disposable fixture accounts, an algorithmically generated 128×128 JPEG, profile scope, mutual friend requests, history, nonce retry, removal and blocking. No production data, image files, handset, microphone or camera are used. The JVM test cannot validate the visual Android picker or layout; test those on a physical Android device with user-chosen image and OS permission flow.
