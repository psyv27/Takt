#!/bin/sh
# Consistent online SQLite backup, without copying TLS keys or reading passwords.
# Run on the accounts host as root. Never publish the resulting SQLite file.
set -eu
umask 077

db=/var/lib/takt-accounts/accounts.sqlite
dir=/var/backups/takt-accounts

if [ "$(id -u)" -ne 0 ]; then
  echo 'Run as root on the Accounts host.' >&2
  exit 1
fi
if ! command -v sqlite3 >/dev/null 2>&1; then
  echo 'Install the Ubuntu sqlite3 CLI first.' >&2
  exit 1
fi
if [ ! -f "$db" ] || [ -L "$db" ]; then
  echo 'Accounts database missing or not a regular non-symlink file.' >&2
  exit 1
fi
if [ -L "$dir" ]; then
  echo 'Backup destination must not be a symlink.' >&2
  exit 1
fi
install -d -m 0700 -o root -g root "$dir"

tmp=$(mktemp "$dir/.accounts-XXXXXXXX")
trap 'rm -f -- "$tmp" "$tmp-journal" "$tmp-wal" "$tmp-shm"' EXIT
trap 'exit 1' HUP INT TERM
sqlite3 -readonly -bail -cmd '.timeout 5000' "$db" ".backup '$tmp'"

app_id=$(sqlite3 -readonly -bail "$tmp" 'PRAGMA application_id;')
[ "$app_id" = 1413565268 ] || {
  echo 'Backup is not a Takt Accounts database.' >&2; exit 1;
}
integrity=$(sqlite3 -readonly -bail "$tmp" 'PRAGMA integrity_check;')
[ "$integrity" = ok ] || {
  echo 'Backup failed integrity check.' >&2; exit 1;
}
foreign_keys=$(sqlite3 -readonly -bail "$tmp" 'PRAGMA foreign_key_check;')
[ -z "$foreign_keys" ] || {
  echo 'Backup failed foreign-key check.' >&2; exit 1;
}

# Unique name; the temporary file and final link are on the same filesystem.
# ln refuses to overwrite an existing backup.
stamp=$(date -u +%Y%m%dT%H%M%SZ)
suffix=${tmp##*-}
out="$dir/accounts-$stamp-$suffix.sqlite"
ln -- "$tmp" "$out"
echo "Verified backup: $out"
