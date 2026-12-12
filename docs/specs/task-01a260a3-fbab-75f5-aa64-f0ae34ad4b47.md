# Age calculation and the TOML content model

Port the age calculation and move all resumé and talks content out of the Latte templates into validated TOML data
files, so adding a job, school, skill or talk later means editing one data file (design §2 "content/", §4 jiff).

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
Crate scaffold (`src/lib.rs`, `src/state.rs`), `make check`.

## Steps
1. `src/domain/age.rs`: `pub fn age_on(date: jiff::civil::Date) -> i16` (whole years since 1991-04-21) and
   `pub fn age_now(clock: &dyn Clock) -> i16` using Europe/Prague "today"; `experience_years(age) = age - 18`.
   Introduce `src/clock.rs`: `trait Clock: Send + Sync { fn now(&self) -> jiff::Timestamp; }` with `SystemClock`
   and `FixedClock` (used by many later tests). Add `jiff` with `tzdb-bundle-always`.
2. Content files under `content/` (TOML, UTF-8), extracted **verbatim** from `app/templates/Homepage/resume.latte`
   and `talks.latte` (texts, URLs, alt texts, order, HTML inside descriptions such as `<a>`, `&nbsp;`, `—`):
   - `content/experience.toml`: `[[job]]` × 8 — `period`, `logo` (asset path relative to `assets/`, e.g.
     `images/bloomreach-logo.png`), `logo_alt`, `title`, `company`, `location`, `description_html`.
   - `content/education.toml`: `[[school]]` × 3 — `period`, `title`, `faculty` (optional), `school`,
     `thesis_url` (optional, e.g. `/files/dp.pdf`), `thesis_label` (optional, "Download Thesis (czech)").
   - `content/skills.toml`: `[[skill]]` × 21 — `name`, `description_html`, `gif` (absolute URL or asset path such as
     `img/go.gif`); `other = [..13 strings..]`; `less_used = [..10 strings..]`.
   - `content/projects.toml`: `[[project]]` × 1 — `period`, `logo`, `logo_alt`, `title`, `location`,
     `description_html`.
   - `content/talks.toml`: `[[talk]]` × 6 — `title`, `date` (display string as today, e.g. "Jun 10, 2025"),
     `venue`, `description_html`, `ai_generated` (bool → the gpt.webp icon), media = either `youtube_id` or
     `image` + `image_alt`, `[[talk.link]]` with `url`, `icon` (font-awesome class, e.g. `fa-slideshare`), `label`,
     `extra_class` (optional, e.g. `margin-top-10` — the PHP markup wraps some links in `<p class="margin-top-10">`
     and some in plain `<p>`; model whatever the template has so the port can reproduce it exactly).
   If an entry's markup has a variant not covered above, add an optional field rather than dropping the variance.
3. `src/content/mod.rs`: serde structs (`#[serde(deny_unknown_fields)]`), `Content::load() -> Result<Content, ContentError>`
   from the files embedded with `include_str!`, plus `validate()`: required strings non-empty and trimmed; every
   `logo`/local `gif`/`image` path exists in the embedded assets (use the existing asset lookup in `src/assets.rs`);
   external URLs start with `https://`; `youtube_id` matches `^[A-Za-z0-9_-]{11}$`; exactly one media kind per talk;
   skill names unique; the "webalized" skill ids (lowercase, non-alphanumerics collapsed to `-`, trimmed of `-`)
   unique. Put `webalize()` in `src/content/mod.rs` with unit tests ("CI/CD" → "ci-cd", "AI and LLMs" →
   "ai-and-llms", "Javascript/Typescript" → "javascript-typescript", "IaaC and Configuration" →
   "iaac-and-configuration") — it must equal Nette's `Strings::webalize` for all 21 names (check against the
   PHP source behaviour: lowercase ASCII, other chars → `-`).
4. Load content once at startup into `AppState` (`Arc<Content>`); a load/validation error aborts startup (exit 2)
   with a clear log line.

## Tests
- age: 2001-05-01 → 10, 2011-05-01 → 20, 2021-01-01 → 29, 2026-04-20 → 34, 2026-04-21 → 35; experience 35 → 17.
- `age_now` with a FixedClock at 2026-04-20T22:30:00Z (= 2026-04-21 00:30 in Prague) → 35 (time zone matters).
- content: loads; counts 8/3/21/13/10/1/6; first job title "Staff DevOps Engineer" company "Bloomreach"; first talk
  "APPLICATION AVAILABILITY" with youtube id `LV66HJRUnHY`; validation rejects (via `Content::from_strs` test helper)
  a missing logo asset, an `http://` URL, a bad youtube id, a talk with both media kinds, duplicate skill names.
- A test that each content text from the Latte files appears in the TOML (spot check ≥ 1 distinctive phrase per
  entry, e.g. "850&nbsp;brands", "Currys", "André Citroën").

## Verify
`make check` green.

## Out of scope
Rendering (template tasks). Do not change texts — typos included (e.g. "seconday", "bussnies") stay as they are.
