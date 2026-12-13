# Discord notifier

Deliver contact messages to Discord like the PHP `Mailer`, but safely: no mention injection, Discord's 2000-character
limit respected, control characters stripped, strict timeouts (design §8.5). Behind a `Notifier` trait so other
channels can be added later.

## Context (read first)

Part of the kozak.in rewrite from PHP (Nette) to Rust + TypeScript in repo `personal-web`. The binding contract is
`docs/rewrite/design.md` (section numbers below refer to it); facts about the PHP implementation are in
`docs/rewrite/facts.md`. Read both before you start. The PHP code (`app/`, `public/`) is the source of truth for
markup and texts until it is removed; after removal use `git show 29c0a25:<path>`.

## Ground rules

- Branch: work on `rust-rewrite`. Start: `git checkout rust-rewrite` (if not on it) and `git pull --ff-only`.
  End: commit, then `git push -u origin rust-rewrite`. Never push to `master`, never force-push, never open a PR
  unless this spec says so.
- Guard: if a prerequisite named under "Requires" is missing from the tree, do not build it yourself as a side quest
  beyond what this spec asks — stop, write what is missing into the task summary and fail the task.
- Rust is installed for the user in `~/.cargo/bin` (it may not be on PATH: use `$HOME/.cargo/bin/cargo` or
  `source "$HOME/.cargo/env"`). Run `make check` before committing (as a Botka task: through the Botka verification
  tool `start_verification`, see the user-level CLAUDE.md). Commit only a green tree.
- Deviations from design.md go into `docs/rewrite/deviations.md` (date, section, what, why).
- No secrets in git; tests use fake values.

## Requires
Crate scaffold, `Config` with `discord_webhook_url`, `Clock`.

## Steps
1. `src/notify/mod.rs`: `ContactMessage { name, email, content }`; a `Notifier` trait usable as
   `Arc<dyn Notifier>` (boxed future or native async fn + a dyn-compatible wrapper — your choice, documented).
2. `src/notify/discord.rs`: `DiscordNotifier::new(webhook_url, clock)`; reqwest client per §8.5; text
   `__**NEW MESSAGE - {YYYY-MM-DD HH:MM Europe/Prague}**__\n**Name:** {name}\n**Email:** {email}\n\n{content}`;
   sanitising (name/email: all control chars removed; content: ASCII control chars except `\n` removed,
   `\r\n` → `\n`); split > 2000 chars into chunks ≤ 2000 chars on char boundaries (prefer the last `\n` within the
   last 200 chars of a chunk); POST each chunk as
   `{"username":"kozak.in BOT","content":chunk,"allowed_mentions":{"parse":[]}}` in order; stop at the first non-2xx
   or transport error → `NotifyError`. Never log content; log status code and chunk count.
3. `src/notify/log.rs`: `LogNotifier` (development without webhook) logging lengths only.
4. `CapturingNotifier` for tests behind a `test-util` cargo feature (enabled for `tests/` via a dev-dependency on
   the crate itself with that feature, or `required-features`), storing messages, switchable to fail.
5. `AppState` gets `notifier: Arc<dyn Notifier>` chosen from config.

## Tests (wiremock in `tests/discord.rs` + unit)
- Payload JSON exact for name "Jan", email "jan@example.com", content "Hello there" with FixedClock
  2026-12-10T14:05:00Z → contains "NEW MESSAGE - 2026-12-10 15:05"; `allowed_mentions.parse == []`; username exact.
- `@everyone` in content stays text and `allowed_mentions` is present.
- name "a\nb\u{0007}c" → "abc"; content `\r\n` and `\u{0000}` cleaned.
- 1950-char content → 2 POSTs, each ≤ 2000 chars, concatenation equals the full text.
- mock 500 → Err; mock delay 6 s → Err after ~5 s; 204 → Ok; 302 → Err (no redirect follow).
- User-Agent `kozak-in/<crate version>`.

## Verify
`make check` green.
