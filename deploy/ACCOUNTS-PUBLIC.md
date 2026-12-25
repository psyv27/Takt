# Public Accounts HTTPS pilot

The intended built-in Accounts address in the Windows and Android clients is **https://92.5.16.202** (TCP 443). On Windows and Android, the account sign-in screen is the primary startup view. **Takt** is selected by default, so there is no server address to type. The operator must initialize the account database and start the public service before sign-in is available.

For another trusted Accounts deployment, choose **Other server** (`Другой сервер`) on the sign-in screen, enter its HTTPS origin, and sign in or register there. Use **Takt server** (`Сервер Takt`) to switch back. Switching clears the password field. Use disposable credentials for private test servers; do not reuse production passwords on a different server.

The Accounts service and the existing two-person TKR2 relay are independent. Public Accounts uses TCP 443. The legacy pilot relay stays on TCP 7443 with its original invitation and organizer-key flow; do not restart, replace, or remove it as part of this deployment. Community chat stores readable message text on the Accounts server (TLS in transit, not E2EE). The group voice development protocol uses the same public Accounts origin; it requires the matching, separately verified Accounts version. Do not assume the live pilot is upgraded. See [group voice and staging tests](../GROUP-VOICE.md).

## Server configuration

For generic setup, local development, Node.js 24.15+ installation, owner provisioning and backups, see [ACCOUNTS.md](ACCOUNTS.md). The account database is private and persistent; initialize the single owner interactively as described there, with a unique password. Do not store passwords, database contents, signing keys, TLS private keys or organizer keys in Git.

The public mode is explicit. Set `TAKT_ACCOUNTS_PUBLIC_IPV4=92.5.16.202` and `TAKT_ACCOUNTS_PORT=443`; do not set `TAKT_ACCOUNTS_LAN_IPV4` at the same time. The service binds to `0.0.0.0:443` for the cloud NAT, with canonical origin `https://92.5.16.202`. Without the public or LAN configuration it still listens on loopback by default, for local tests.

The server requires TLS 1.3 with a currently valid certificate containing that exact IP in the Subject Alternative Name. Release clients require the normal OS trusted CA chain and validate the server identity; they do not disable verification or follow redirects. For public service, issue and renew a publicly trusted IP certificate, not a private test certificate. The deployed pilot uses a dedicated Let's Encrypt IP certificate, with full chain and private key available to systemd as protected credentials.

The two deployment samples describe the public instance configuration, not a one-click installer:

- [takt-accounts-public.service](takt-accounts-public.service): install this as `/etc/systemd/system/takt-accounts.service` only on the dedicated Accounts host once the user, Node runtime, source, private state directory and TLS credentials are prepared. The unit runs as the unprivileged `takt-accounts` user with only the port-binding capability, private database state, restricted resources and systemd-loaded TLS credentials.
- [renew-accounts-cert.sh](renew-accounts-cert.sh): install as a root-owned executable Certbot deploy hook (for example, `/etc/letsencrypt/renewal-hooks/deploy/takt-accounts-renew`). It handles only the configured IP lineage, verifies the chain, IP and expiry against system CA trust, then restarts only the Accounts unit if it is running. Keep automated renewal active and monitor expiration. This script does not issue a certificate.

Do not expose extra VM services for this setup. Use a firewall scoped to the existing relay and required HTTPS service; keep SSH access restricted. Never disable certificate verification or use an insecure HTTP fallback to make sign-in work.

## Before publishing a build

1. Confirm the running service has a persistent owner-initialized database and loads the correct full chain. Confirm the renewal timer and deploy hook are operational.
2. From a separate machine, check the normal trusted TLS connection to `https://92.5.16.202/` and verify the IP matches the certificate. The home page should return 200 and unauthenticated `/api/me` should return 401. A wrong Host or Origin must be rejected. Do not use insecure client flags or manually trust a production test CA.
3. Use the clean Windows and Android clients to confirm the default origin and alternate server switch. Run registration and login checks with disposable test identities in an isolated QA database, not the production owner's credentials.
4. Run the Windows tests, Accounts tests and Android Gradle checks in the release workflow. The APK must be signed and verified. Real Android device testing and two-network private-room audio are separate from the build checks.

If the public IP changes, update the Accounts server, both client defaults and certificate renewal configuration together; issue a trusted certificate for the new address before publishing replacement clients.
