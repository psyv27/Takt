# Voice and visual quality alpha

This compatible milestone improves community voice and visual quality without adding a new service, port, provider, codec dependency or changing the original TKR2 private relay. It uses the same account authentication and trusted HTTPS/WSS. Media is transient, not end-to-end encrypted or recorded by Takt.

## Voice

New clients explicitly negotiate version 2: mono 16 kHz μ-law at 40 ms per frame, 640 speech bytes (128 kbit/s before framing/transport). The previous version 1 is mono 8 kHz μ-law, 320 bytes per 40 ms (64 kbit/s). This is a custom wider-band μ-law framing, not Opus. More speech-frequency detail is retained, subject to the actual microphone, device route, browser/OS audio processing and network. The established 40 ms timing and small bounded client playback queue remain; do not confuse codec bandwidth with actual latency or quality on every device.

A new client requests a version-scoped ticket and canonical v2 WebSocket. Only an explicit unsupported-ticket `400 invalid_request` can trigger a fresh v1 request for an older compatible server. Authentication, access, certificate, rate and connection failures never trigger downgrade. Mixed clients share the same voice channel: same-version packets are forwarded byte-for-byte; the server converts one bounded frame only when needed, low-pass filtering 16→8 kHz and interpolating 8→16 kHz. An old client never receives a larger frame. An old speaker's original narrowband signal cannot regain missing frequencies merely by upsampling.

Muted join, explicit unmute, local per-participant gain/device selection, foreground Android/Web audio, permission handling and access revocation are unchanged. Platform noise suppression, echo cancellation or device processing may help when available, but are not guaranteed on every microphone, OS or browser. No test captures real microphones or plays through physical speakers.

## Camera and screen quality

The visual protocol negotiates its own version independently of voice. V2 exposes these bounded profiles; frame rate is a ceiling, not a guarantee. Landscape and portrait fitting preserve source aspect ratio.

| Profile | Typical purpose | Max side / area | FPS ceiling | Max JPEG payload | Per-source byte budget |
| --- | --- | --- | --- | --- | --- |
| Legacy | Older client compatibility | 960 / 518,400 pixels | 5 | 48 KiB | 80 KiB/s |
| Motion | Camera or moving screen | 960 / 518,400 pixels | 12 | 64 KiB | 160 KiB/s |
| Screen | Readable selected screen/window (screen kind only) | 1280 / 921,600 pixels | 8 | 96 KiB | 160 KiB/s |

Enhanced motion and screen profiles are intentionally invisible to old v1 visual clients; choose the explicit legacy/compatibility profile when sharing with older clients. New clients can watch both old and new legacy sources. The pilot still permits two publishers globally, one source per account, and at most one screen source per channel. A viewer chooses what to watch. The original consented pointer overlay never operates the host OS; separate v3 [attended desktop assistance](DESKTOP-ASSISTANCE.md) requires explicit additional local consent and arm.

The service limits actual forwarded visual bytes across subscribed viewers to 768 KiB/s plus a bounded burst, with per-source fairness. At full 16-peer voice occupancy, 8 people/channel, 25 audio frames/s and v2 framing, the maximum steady voice fanout is about 1.875 MB/s. For the current E2 Micro pilot, Oracle lists [Always Free resources](https://docs.oracle.com/en-us/iaas/Content/FreeTier/freetier_topic-Always_Free_Resources.htm) with up to 50 Mbps internet bandwidth and 10 TB monthly outbound transfer across the tenancy. The configured application-level voice plus visual ceiling is about 2.66 MB/s (21 Mbps), before TLS, text and relay overhead. These limits bound queueing and free-tier traffic; they are not promises of unlimited usage or exact monthly costs, and relay traffic, TLS overhead and provider quotas remain relevant. Visual frames under congestion are dropped, not buffered or retransmitted. Complex images may need lower JPEG quality, frame rate or resolution; readable 720p screen content trades motion for detail. Voice and text retain priority through independent transports.

## Verification

The independent loopback test `integration/quality-contract.test.mjs` uses actual TLS and eight authenticated synthetic clients. It measures 6 kHz amplitude retained by v2, low-frequency preservation and alias suppression on v1 conversion, real higher-rate distinct JPEG delivery, mixed visual compatibility, bounded viewer-counted actual forwarded bytes, concurrent voice/text, and revocation. JPEG test fixtures are deterministic generated color/text grids (no personal images, screen capture, external assets or hardware). Browser and native/Android tests must also verify real negotiated transmission, device/capture lifecycle, stable moving preview and fallback. The separate exact old-build staging database must survive an upgrade and rollback unchanged; production is deployed only after CI and staging verification.

Actual microphone/speaker, camera, display picker, network and device-specific performance remain user acceptance checks. Do not interpret synthetic measurements as a claim that every phone or exclusive fullscreen game has been hardware-tested.
