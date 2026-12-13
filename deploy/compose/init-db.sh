#!/bin/sh
# Creates the TexInk and Zitadel databases on first start.
set -eu
psql -v ON_ERROR_STOP=1 --username postgres <<SQL
CREATE ROLE texink LOGIN PASSWORD '${TEXINK_DB_PASSWORD}';
CREATE DATABASE texink OWNER texink;
CREATE ROLE zitadel LOGIN PASSWORD '${ZITADEL_DB_PASSWORD}';
CREATE DATABASE zitadel OWNER zitadel;
SQL
