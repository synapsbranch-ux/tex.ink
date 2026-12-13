#!/usr/bin/env bash
# Backup and restore drill: backs up $DATABASE_URL with texink-cli, restores
# it into a fresh database and checks the row counts match. CI runs it; run
# it against a staging copy before trusting a new backup setup.
set -euo pipefail
cli=${TEXINK_CLI:-target/debug/texink-cli}
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
export TEXINK_CONFIG=/nonexistent.toml
export TEXINK_DATABASE__URL="$DATABASE_URL"
export TEXINK_BACKUP__KEY="$(openssl rand -base64 32)"
export TEXINK_BACKUP__STORAGE__LOCAL_PATH="$dir"

"$cli" backup create
name=$("$cli" backup list | awk 'END { print $1 }')
"$cli" backup verify "$name"

drill="${DATABASE_URL%/*}/texink_restore_drill"
psql "$DATABASE_URL" -qc 'DROP DATABASE IF EXISTS texink_restore_drill'
psql "$DATABASE_URL" -qc 'CREATE DATABASE texink_restore_drill'
"$cli" backup restore "$name" --to "$drill"

counts='SELECT (SELECT count(*) FROM users), (SELECT count(*) FROM projects),
               (SELECT count(*) FROM _sqlx_migrations)'
before=$(psql "$DATABASE_URL" -tAc "$counts")
after=$(psql "$drill" -tAc "$counts")
psql "$DATABASE_URL" -qc 'DROP DATABASE texink_restore_drill'
if [ "$before" != "$after" ]; then
  echo "restore drill failed: $before before, $after after" >&2
  exit 1
fi
echo "restore drill passed ($before)"
