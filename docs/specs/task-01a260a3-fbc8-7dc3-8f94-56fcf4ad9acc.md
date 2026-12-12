# Contact page

Render `/contact` like today (`app/templates/Homepage/contact.latte`), with a fresh signed captcha challenge whose
integral is rendered server-side as MathML (no MathJax, no CDN), a hidden token, a honeypot field and the three
contact boxes.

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
Base layout, captcha domain (`CaptchaSigner`, `random_challenge`) in `AppState`.

## Steps
1. `templates/pages/contact.html`: same structure, classes, ids, placeholders, maxlengths and texts as the Latte
   template and the Nette-rendered form in `docs/rewrite/reference/contact.html` (form `id="contact_form_main"
   class="contact-form"`, add `method="post" action="/contact" novalidate`; field types exactly as Nette rendered
   them; the submit input with value "SEND MESSAGE", class `contact-form-button`, id `contact_form_main_button`).
   Add: hidden `captcha_token`; honeypot
   `<div class="hp-field" aria-hidden="true"><label>Website<input type="text" name="website" tabindex="-1" autocomplete="off"></label></div>`
   hidden via a rule in a new file `assets/css/rewrite.css` (off-screen positioning — no inline style), loaded after
   `responsive.css` in the layout; an empty `<div id="contact_form_messages" role="alert" aria-live="polite"></div>`
   as the first child of the form for client-side errors; a `<noscript>` paragraph inside the form: "The contact
   form needs JavaScript. You can also write me an e-mail — see Professional Details." (class `alert alert-danger`).
   Also add an empty `<div id="contact_success" hidden></div>` in the layout position where the PHP flash message
   appeared (above the page content, inside `.row`) — only on the contact page — so the frontend can show the success
   message in the same place.
2. MathML: `templates/partials/integral.html` renders
   `<p class="integral" data-d3=".." data-d0=".." data-lower=".." data-upper=".."><math display="block"><mrow><msubsup><mo>∫</mo><mn>{lower}</mn><mn>{upper}</mn></msubsup><mo>(</mo><mn>{d3}</mn><msup><mi>x</mi><mn>3</mn></msup><mo>+</mo><mn>{d0}</mn><mo>)</mo><mspace width="0.3em"></mspace><mi>d</mi><mi>x</mi></mrow></math></p>`
   (the `p` replaces the MathJax `<p>` and stays the first `p` in that `li`). Add minimal MathML sizing to
   `assets/css/rewrite.css` so it is roughly the size MathJax rendered (compare with a production screenshot).
3. Route `GET /contact`: new random challenge + issued token per request; `Cache-Control: no-store` (it carries a
   token). Title "Contact me", nav CONTACT active.
4. `POST /contact` (no-JS form post) → 303 redirect to `/contact` — the API is JSON only (design §7); the frontend
   intercepts submit.

## Tests (`tests/contact_page.rs`)
- 200, title "Contact me | Tomas Kozak"; contains "SAY HELLO", "Your message", "wxfffqt", "Pehapkari",
  "+420 730996957".
- ids `#contact_form_main_name`, `_email`, `_content`, `_captcha`, `_button` exist; maxlength 200/200/2000.
- `p.integral` data attributes form a challenge from the table and the hidden `captcha_token` verifies (through
  `CaptchaSigner` with the same FixedClock advanced by 10 s) to the same challenge.
- Two requests give different tokens; `Cache-Control: no-store`.
- Honeypot input exists with `tabindex="-1"`; no inline code.
- Structure compare vs reference contact.html excluding the integral `p` subtree, the honeypot, the messages div,
  the noscript and the success placeholder.
- `POST /contact` → 303 `Location: /contact`.

## Verify
`make check` green; agent-browser screenshot of /contact (private session) vs production — integral looks
reasonable; note it in the summary.
