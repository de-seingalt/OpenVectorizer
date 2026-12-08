# Corpus provenance

Everything is rebuilt by `scripts/fetch-corpus.sh` from pinned, **royalty-free** sources.
Normalization is limited to: a fixed render size, `currentColor` replaced, a white background for icons.
These files serve only as test data and are not distributed with the application.
Logos may be trademarks of their owners: they are used here only as test cases.

| Folder | Source | Commit | Licence |
|---|---|---|---|
| `flags/` | [lipis/flag-icons](https://github.com/lipis/flag-icons) | `4612960f` | MIT |
| `illustrations/noto-*` | [googlefonts/noto-emoji](https://github.com/googlefonts/noto-emoji) (`2D/svg`) | `99701e07` | Apache-2.0 |
| `illustrations/fluent-*` | [microsoft/fluentui-emoji](https://github.com/microsoft/fluentui-emoji) | `1ffb34c7` | MIT |
| `icons/lucide-*` | [lucide-icons/lucide](https://github.com/lucide-icons/lucide) | `9cb3934c` | ISC |
| `icons/phosphor-*` | [phosphor-icons/core](https://github.com/phosphor-icons/core) | `2b75f3ad` | MIT |
| `logos/`, `emblems/`, `signatures/`, `pictograms/`, `drawings/`, `photos/` | Wikimedia Commons, list: [`commons.tsv`](commons.tsv), per-file credits: [`COMMONS.md`](COMMONS.md) | — | public domain / CC0 (checked automatically) |
| `lettering/`, `pixelart/` | created for the project (`scripts/gen_corpus.py`) | — | MIT OR Apache-2.0 |
| `../fonts/` | [google/fonts](https://github.com/google/fonts): Pacifico, Caveat, Bebas Neue, Abril Fatface | `50268007` | OFL-1.1 (licences included) |
