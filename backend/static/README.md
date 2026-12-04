# Web UI assets

Embedded in the `granit-server` binary (`src/web/assets.rs`) and served under
`/static/` with a content hash in each URL.

- `style.css`: the hand-written stylesheet; colours and type scale follow the
  docs site's pebble theme (`docs/theme/static/css/theme.css`).
- `icon.svg`: the favicon and top-bar logo.
- `copy.js`: the copy buttons (`<button data-copy="<id>" hidden>`), hand-written;
  a file because the Content-Security-Policy allows no inline script.
- `htmx-4.0.2.min.js`: htmx **4.0.2**, unmodified, downloaded from the
  release asset
  <https://github.com/bigskysoftware/htmx/releases/download/v4.0.2/htmx.min.js>
  (SHA-256 `fd25ba3fe5e44768756f23862a6daa4f928192199a121e825e882e719bc8aabd`).
  To upgrade, replace the file with the new release's `htmx.min.js` under the
  new version's name, update the name in `src/web/assets.rs`, and this note.
  Read the htmx 4 docs (<https://four.htmx.org/>), not htmx 2 ones.
