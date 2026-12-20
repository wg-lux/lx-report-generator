# lx-report-generator

`report_pdf_renderer` is a small Rust command-line program that turns a JSON
report payload into a PDF. `endoreg-db` writes the payload to a file and runs the
program with `subprocess`, so the backend needs no PDF library of its own.

The renderer uses a simple layout engine (text flow with explicit page breaks)
and the built-in Helvetica font. The same payload always produces the same
layout.

## Install

From PyPI, into the Python environment that runs the backend:

```bash
python -m pip install lx-report-generator
report_pdf_renderer --help
```

Wheels exist for Linux (x86-64 and ARM64, glibc and musl), macOS (Intel and
Apple silicon) and Windows (x86-64). Other systems build from the source
distribution and need a Rust toolchain.

Or build the binary from source:

```bash
cargo build --release
# binary: target/release/report_pdf_renderer
```

## Usage

```bash
report_pdf_renderer --input payload.json --output report.pdf
```

| Exit code | Meaning |
| --- | --- |
| `0` | The PDF was written. Recoverable problems, such as a missing image, are logged to stderr as `warning: ...`. |
| `1` | Nothing usable was written. A one-line `Error: ...` on stderr says why: unreadable input, invalid JSON or an invalid layout. |

### Use from `endoreg-db`

The backend reads the binary's path from `ENDOREG_REPORT_PDF_RENDERER_BIN`. When
the package is installed in the backend's environment, point the variable at it:

```bash
export ENDOREG_REPORT_PDF_RENDERER_BIN="$(command -v report_pdf_renderer)"
```

If the binary cannot be found, the backend falls back to its own minimal PDF
output. To check which binary the backend uses:

```bash
python -c 'from endoreg_db.services.report_pdf_renderer import get_renderer_binary; print(get_renderer_binary())'
```

## Payload

All keys are `snake_case`. [examples/report_payload.json](examples/report_payload.json)
is a complete example.

| Key | Type | Description |
| --- | --- | --- |
| `title` | string | Report title, drawn as a level 1 heading and used as the PDF title. |
| `subtitle` | string, optional | Line below the title. |
| `header` | object, optional | `center_name`, `patient_label`, `examination_date`, `report_version`, all optional strings, drawn as one line below the title. |
| `layout` | object, optional | Page size, margins and spacing; see below. |
| `assets_root` | string, optional | Folder that relative image paths are resolved against. |
| `blocks` | array | Content, drawn in order; see below. |

### `layout`

All values are in millimetres and optional.

| Key | Default | Allowed |
| --- | --- | --- |
| `page_width_mm`, `page_height_mm` | 210, 297 (A4) | 0.1 to 5080 |
| `margin_left_mm`, `margin_right_mm`, `margin_top_mm`, `margin_bottom_mm` | 18 | 0 to 5080, leaving room on the page |
| `line_height_mm` | 5.2 | 0.1 to 5080 |
| `paragraph_spacing_mm` | 3 | 0 to 5080 |
| `section_spacing_mm` | 6 | 0 to 5080 |
| `image_spacing_mm` | 4 | 0 to 5080 |

A layout outside these limits is rejected with exit code 1. 5080 mm is the
largest page that PDF viewers accept.

### Blocks

Each block has a `type`. Sizes in a block that do not fit on the page are
ignored with a warning, and the default is used.

| `type` | Fields |
| --- | --- |
| `heading` | `text`; `level`: 1, 2 or 3, default 2 |
| `paragraph` | `text`; line breaks (`\n`) start a new line |
| `spacer` | `height_mm`, default `paragraph_spacing_mm` |
| `sentence_group` | `section_title`, optional; `variables`, optional; `sentences`: list of `{template, enabled, variables}` |
| `image` | `image_path`; `caption`, optional; `width_mm`, default content width up to 120; `height_mm`, default from the aspect ratio |
| `image_grid` | `image_paths`; `title`, optional; `columns`, default 3; `cell_width_mm`, default fills the row; `cell_height_mm`, default ¾ of the width; `captions`, optional |

Images may be PNG or JPEG. If an image cannot be loaded, the PDF shows
`[image missing: <file name>]` in its place and the full path and error are
logged to stderr.

An image caption stays on the page of its image. Grid captions are shortened
with `...` to fit their cell.

#### `sentence_group`

Each sentence is a template in which `{name}` is replaced by the variable
`name`. A sentence's own `variables` override the group's. Unknown variables
become empty. Sentences with `"enabled": false` are skipped.

```json
{
  "type": "sentence_group",
  "section_title": "Findings",
  "variables": {"segment": "sigmoid colon", "size_mm": "8"},
  "sentences": [
    {"template": "Lesion in the {segment}.", "enabled": true},
    {"template": "Estimated size: {size_mm} mm.", "variables": {"size_mm": "9"}}
  ]
}
```

#### `image_grid`

```json
{
  "type": "image_grid",
  "title": "Frames",
  "columns": 3,
  "image_paths": ["frames/f_001.png", "frames/f_002.png"],
  "captions": ["entry", "lesion"]
}
```

## Development

The development shell comes from [devenv](https://devenv.sh). With
[direnv](https://direnv.net), it loads when you enter the folder; otherwise run
`devenv shell`. On first entry it builds the release binary.

```bash
git clone https://github.com/wg-lux/lx-report-generator.git
cd lx-report-generator
direnv allow        # or: devenv shell

cargo test
cargo run -- --input examples/report_payload.json --output /tmp/report_example.pdf
```

CI runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test` and renders the example. It also runs
[scripts/check-version.sh](scripts/check-version.sh), which checks that
`Cargo.lock` and [CHANGELOG.md](CHANGELOG.md) match the version in
`Cargo.toml`.

Work happens on `feature/*` and `fix/*` branches off `prototype`. `main`
follows `prototype` by a daily fast-forward, and releases are tags on `main`.
[BRANCHING.md](BRANCHING.md) describes the policy.

## Releasing

The Python package is `lx-report-generator`, and the version comes from
`Cargo.toml`. Version 0.1.0 was published as `report-pdf-renderer`.

1. On `prototype`, set the new version in `Cargo.toml`, then run
   `cargo update -p report_pdf_renderer` to update `Cargo.lock`.
2. Move the `Unreleased` entries in `CHANGELOG.md` under a new
   `## [X.Y.Z] - YYYY-MM-DD` heading and update the links at the bottom.
3. Merge these changes into `prototype` through a pull request. Wait for the
   daily promotion, or run the `Daily promotion` workflow by hand, until `main`
   contains them.
4. Tag the commit `main` points to and push the tag:

   ```bash
   git switch main && git pull
   git tag -a vX.Y.Z -m "vX.Y.Z"
   git push origin vX.Y.Z
   ```

   The `Release` workflow checks the tag against `Cargo.toml` and checks that the
   tag is on `main`. It builds the wheels and the sdist, publishes them to PyPI
   through Trusted Publishing, and creates a GitHub release with the changelog
   notes.

`main` and `prototype` are protected by repository rulesets: changes need a pull
request with passing `Rust checks` and `Version and changelog`, and review
threads must be resolved. Force pushes and deletion are blocked. Pull requests
to `main` are accepted only from `prototype`, `release/*`, `hotfix/*` or
`dependabot/*`; only the daily promotion's GitHub App may bypass the pull
request rule on `main`.

To rehearse a release, run the `Release` workflow by hand from `prototype`. It
publishes to TestPyPI, and only versions that are not there yet are accepted.

The Trusted Publisher on PyPI and TestPyPI is configured for repository
`wg-lux/lx-report-generator`, workflow `release.yml` and environments `pypi`
and `testpypi`.

### Manual release

If GitHub Actions is unavailable, `make release` builds the Linux x86-64 wheel
and the sdist in a container, tests them and checks the metadata. Then
`make publish` uploads them with the token from `~/.pypirc`. This needs Podman
or Docker, and `uv`. PyPI rejects files that already exist, so use either the
workflow or the manual route for a version, not both.

## License

MIT. See [LICENSE](LICENSE).
