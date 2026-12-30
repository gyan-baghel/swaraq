# Vendored: tinyasr

Source of Telegram's TinyASR speech recognition library, copied unmodified.

- Upstream: <https://github.com/dkaraush/tinyasr>
- Commit: `c2e03f26442ab2e4b9e14c3919a85eede2f86d84` (2026-12-29)
- Licence: Apache-2.0, see `LICENSE`. Upstream relicensed from GPL-3.0 in commit
  `ded454f` (2026-12-29), so this must be that commit or later.

Why it is a copy and not a dependency:

- The crates.io release (`0.1.0`) predates the relicence and is
  GPL-3.0-or-later. Do not depend on it.
- A `git` dependency makes cargo fetch upstream's whole repository, which holds
  every language pack and is about 2 GB.

Only `Cargo.toml`, `LICENSE`, `README.md` and `src/` are kept. To update, copy the
same paths from a newer upstream commit, check its `LICENSE` is still Apache-2.0,
and change the commit above.
