# ADR-0009 — Media library storage: SQLite

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Upstream's media library stores data in NDE (`Src/nde`), a custom record engine with typed fields (`IntegerField`, `Int64Field`, `Int128Field`, `BinaryField`, `FilenameField`, `IndexField`), `Query`/`Filter` and indexes; `ml_local` owns the schema and keeps databases under `Plugins\ml\` (e.g. the album-art cache `art.dat`). There is no documented on-disk format specification, no migration tooling, and no query language beyond NDE's filter API.

The rewrite needs durable, queryable, indexed storage with migrations, full-text search, and artwork blobs.

## Decision

- Use **SQLite via `rusqlite` 0.44** with the `bundled` feature (reproducible builds; no system library dependency).
- Schema (initial): `tracks`, `artists`, `albums`, `genres`, `files` (path, size, mtime, hash), `playlists`, `playlist_items`, `folders` (watched roots), `artwork` (hash, mime, blob), plus an FTS5 virtual table for search.
- Migrations are numbered SQL files applied in a transaction; `PRAGMA user_version` tracks the schema version; opening a newer database than the binary supports fails with a clear error.
- Indexing is incremental (path + size + mtime, optional content hash) and idempotent; scans run on a worker thread and report progress.
- **NDE databases are not imported.** If a future importer is attempted, it must be based on a documented format description and shipped as an explicit, opt-in tool.
- Playlist files remain plain files on disk (M3U/PLS/XSPF); the database stores library state and playlist references, not the authoritative playlist content.

## Consequences

- Real queries, indexes, transactions and full-text search; schema changes are reviewable SQL.
- Bundled SQLite adds a C compile step (`cc`) and ~1–2 MB to the binary; acceptable for reproducible cross-platform builds.
- Users migrating from Winamp keep their playlists and INI settings (imported elsewhere) but not their NDE library — documented in the compatibility matrix.
- FTS5 availability must be verified in the bundled build; if unavailable, fall back to `LIKE`-based search with an index.

## Alternatives considered

- **`redb`** — pure Rust embedded KV store; no SQL, so queries and migrations become hand-written code. Rejected.
- **`sled`** — unmaintained. Rejected.
- **`sqlx` (async)** — brings an async runtime into storage for no benefit; the library is not on the audio path. Rejected.
- **Custom NDE-compatible store** — would preserve user data but requires reverse-engineering an undocumented format and reimplementing a database. Rejected for now.
