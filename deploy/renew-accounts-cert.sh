#!/bin/sh
# This hook only handles the dedicated Accounts IP certificate; relay is untouched.
set -eu
lineage=/etc/letsencrypt/live/92.5.16.202
[ "${RENEWED_LINEAGE:-}" = "$lineage" ] || exit 0
/usr/bin/openssl verify -purpose sslserver -verify_ip 92.5.16.202 \
  -CApath /etc/ssl/certs -untrusted "$lineage/chain.pem" "$lineage/cert.pem"
/usr/bin/openssl x509 -in "$lineage/cert.pem" -checkend 86400 -noout
# systemd loads a fresh private credential copy when this service restarts.
/usr/bin/systemctl try-restart takt-accounts.service
