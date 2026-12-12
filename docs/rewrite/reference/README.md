# Reference HTML of the PHP production site

Rendered HTML of https://kozak.in, captured on 2026-12-12 with `curl -s` from botel, while production still ran the
PHP (Nette) image (responses set `PHPSESSID`). Same pages as the visual baselines in `e2e/tests/__screenshots__/`:

| File | URL | Status |
|---|---|---|
| `home.html` | `/` | 200 |
| `resume.html` | `/resume` | 200 |
| `contact.html` | `/contact` | 200 |
| `my-setup.html` | `/my-setup` | 200 |
| `talks.html` | `/talks` | 200 |
| `not-found.html` | `/this-page-does-not-exist` | 404 |

These are read-only references for porting the markup (design.md §11.5); don't edit them. Parts that differ on
every request and must not be copied as-is:

- the CSP `nonce="…"` on `<script>` tags,
- on `/contact` the Nette CSRF field `_token_` (bound to the `PHPSESSID` session that request got) and the random
  captcha (`captchaSerialized` hidden field and the formula in the first `<p>` of its `<li>`),
- the age, the experience (age − 18) and the footer year, which change with the date.

Session cookies (`PHPSESSID`, `_nss`) are in the response headers, not in these files; the port sets no cookies.
The whitespace between tags is collapsed by Latte's `{block|strip}`, which is how production serves it.
