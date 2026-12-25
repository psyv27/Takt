# Takt

Takt is a small chat app for Windows and Android. Join a community to exchange text messages across devices, or open a private room for a two-person voice call on Windows. This is an alpha for a closed pilot.

## Download

| Platform | Latest build | Installation |
| --- | --- | --- |
| Windows 10 or 11, x64 | [Download Takt for Windows](https://github.com/psyv27/Takt/releases/latest/download/Takt-Windows-x64.exe) | Save the portable EXE and open it. No installer or background service is required. |
| Android 10 or later | [Download Takt for Android](https://github.com/psyv27/Takt/releases/latest/download/Takt-Android.apk) | Open the APK on your phone and review the Android installation prompt. |

[All releases](https://github.com/psyv27/Takt/releases) · [SHA-256 checksums](https://github.com/psyv27/Takt/releases/latest/download/SHA256SUMS.txt) · [Build history](https://github.com/psyv27/Takt/actions)

Sign in to GitHub with access to this private repository before downloading. Use the EXE or APK under **Assets**. The source archives contain code. The Windows binary is unsigned. Check the Android signing note on each release before updating. A different signing key can require a fresh install, which clears local app data.

## Choose how to connect

- **Community text chat on Windows and Android** requires the HTTPS address of a Takt Accounts server. Ask your pilot organizer for the address and a community invitation. Sign in or register, join with the invitation, then open a text channel. The app shows the latest 50 messages. TLS protects messages in transit. The server stores readable text.
- **Private rooms on Windows** work without an account. Both people need compatible builds. For Internet mode, the host enters the relay address and organizer key, creates a room, and shares only the invitation. The guest pastes the invitation and joins. For a local connection, select a shared LAN or VPN address instead.

The Accounts address and the relay address serve different purposes. A relay alone cannot provide Android chat. Group voice, screen sharing and remote control are not available in the current pilot.

## Your first Windows call

1. Send the single-use invitation privately. It contains a secret and expires after five minutes.
2. Join voice when you are ready. The microphone starts muted. Use **Ctrl + Alt + M** if the shortcut is available, or click the microphone button.
3. Leave voice to keep chatting, or leave the room to end the session. You will need a new invitation next time.

Use headphones to prevent feedback. Voice uses the default Windows devices and narrowband GSM audio. If the start of quiet words gets cut off, disable silence suppression. Private room messages stay in memory. The experimental encrypted transport has not had an independent audit. Avoid using the pilot for sensitive conversations.

## Source branches

The downloadable pilot is built from [feature/accounts-v1](https://github.com/psyv27/Takt/tree/feature/accounts-v1). See the [build guide](https://github.com/psyv27/Takt/blob/feature/accounts-v1/README.md#build-from-source) and [Android project](https://github.com/psyv27/Takt/tree/feature/accounts-v1/android).

The source on `main` still contains the original Windows 0.1 client. That version supports a two-person room over a LAN or a private VPN with direct connectivity. Both people must use the same version. Choose the local IPv4 address, create a room and send the code to your friend. For a single-PC test, open two copies, use loopback and keep both microphones muted. The legacy screen button launches Microsoft Quick Assist separately. The newer pilot omits that integration.
