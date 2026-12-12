# TexInk task runner. Run `just --list` for every recipe.

set dotenv-load := false

default:
    @just --list

# Start the whole stack for development.
dev:
    cargo run -p texink-server -- --config texink.toml

# Format, lint and type-check everything.
check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    pnpm -r --if-present check
    pnpm -r --if-present lint

# Run every test.
test:
    cargo test --workspace
    pnpm -r --if-present test

# Build release binaries and the frontends.
build:
    cargo build --release --workspace
    pnpm -r --if-present build

# Apply database migrations.
migrate:
    cargo run -p texink-cli -- migrate

# Regenerate the OpenAPI document the API client is generated from.
openapi:
    cargo run --quiet -p texink-server -- --print-openapi > packages/api-client/openapi.json

# Build the server and compiler images for amd64 and arm64.
images:
    docker buildx build --platform linux/amd64,linux/arm64 -f images/server.Dockerfile -t texink/server .
    docker buildx build --platform linux/amd64,linux/arm64 -f images/compiler.Dockerfile -t texink/compiler .
