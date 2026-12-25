# Friends, profiles, avatars and direct messages (alpha)

## How it works

Sign in to Takt as usual. Your existing unique username remains your stable identity; other people use the exact @username to find you. Your optional display name and short profile description are separate and do not change your username, password, community membership or roles. The client can show initials when no avatar is set.

Choose a local photo explicitly in your profile, review the small square preview, and save it or remove the existing avatar. The client crops and re-encodes the selected image as a clean 128 × 128 baseline JPEG of at most 32 KiB. The service validates the actual dimensions, structure and metadata. It does not accept a remote image URL, local file path or EXIF metadata. A profile/avatar is available only to the account itself, accepted contacts or people with actual shared community membership. Unshared pending requests receive minimal identity information; blocks remove that other-person profile access. These rules are enforced by the service, not just hidden buttons.

Use the exact username lookup, then send a friend request. Receiving a request does not accept it automatically. The recipient can accept or decline; the sender can cancel. An accepted relationship is mutual. Remove a friend or block a username to prevent further requests/messages between the pair; unblocking does not silently recreate the relationship. The service bounds lookup and contact actions to discourage username guessing, repeated requests and spam. There is no public member-directory enumeration through this feature.

Both accepted contacts may exchange ordinary direct text messages. Select the conversation explicitly; it never starts a microphone, camera, screen share or remote-control session. Older server versions can continue their original community features but do not support this new social API. Existing voice/media/desktop consent and viewing controls retain their original safety rules. When a client must leave an active call to navigate to a different social scope, it requires an explicit choice rather than continuing hidden capture.

## Privacy and storage

These are **private, participant-scoped messages, not end-to-end encryption**. HTTPS/TLS protects transport; the Accounts server stores readable direct-message text and its administrators can access the underlying server/database. The application's global-owner/admin role does **not** bypass the two-participant authorization checks or gain another person's private conversation or profile/avatar access. There are no fake unread counts or public presence assumptions.

A sent message is persisted and can be read again after a restart. Each page is at most 50 messages, in chronological order. Existing history remains available read-only to its two original participants after friendship removal or a block, but sending requires a current accepted relationship and no block in either direction. Unrelated accounts cannot access a conversation by guessing identifiers. Message retries use an account-and-peer-scoped nonce and do not duplicate an acknowledged send.

The pilot's direct-message storage is bounded: at most 500 retained messages per pair, 10,000 messages across the service and 200 retained history peers per account. Reaching a cap rejects new unique messages with a clear quota error; it does **not** automatically erase old messages. Existing valid retry receipts and histories remain intact. The contact/catalog and avatar budgets are also bounded. These are pilot limits, not a promise of unlimited archival storage.

## Compatibility and safety verification

The social tables are a separate additive, transactional extension of the existing Accounts database. The core schema version remains 2 so the previously released Build21 binary can open a migrated database, keep using the original community functions, and preserve the social rows for the next compatible server. Deployment uses a validated private pre-backup and an independently tested rollback/re-upgrade on a disposable copy; it does not replace an actively used database with a stale backup.

Verification uses synthetic accounts, generated avatar fixtures and trusted local HTTPS. It covers exact username/membership scope, profile and avatar access, explicit request direction, blocking and removal, message nonce replay/conflict, bounded pagination and persistence, denial of unrelated/global-owner access, rate limits and the hard no-prune storage caps. Real-device image pick and hardware acceptance remain separate from synthetic UI and protocol tests.
