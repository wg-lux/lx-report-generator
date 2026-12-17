# AGENTS.md (lx-report-generator)

## Purpose
Standalone Rust CLI that renders persisted report-template payloads to PDF.

This tool is intended to be installed separately and called from Python (`subprocess`) by `endoreg_db`.

## Design constraints
- Keep the CLI stable: `--input <json> --output <pdf>`
- JSON keys must be `snake_case`
- Do not depend on Django or Python internals inside this repository
- Prefer deterministic rendering for the same payload input
- Keep partial rendering resilient: missing images should not crash the whole PDF

## Input contract
- Input is a JSON document payload
- Supports ordered blocks (`heading`, `paragraph`, `spacer`, `sentence_group`, `image`, `image_grid`)
- `sentence_group` should support template substitution using `{variable_name}` placeholders
- `assets_root` should be honored for relative image paths

## Performance / implementation guidance
- Prefer streaming/simple layout logic over complex DOM/CSS engines
- Avoid unnecessary allocations in image-heavy rendering paths
- Keep page-break logic explicit and easy to reason about
- Log recoverable rendering errors to stderr and continue

## Compatibility expectations
- Output must be a valid PDF file readable by common viewers
- Keep generated PDFs stable enough for snapshot/integration testing (allowing metadata differences)
- Backward compatibility of payload fields is preferred; add new fields as optional

## Local development
```bash
devenv shell   # or let direnv load it
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
cargo run -- --input examples/report_payload.json --output /tmp/report_example.pdf
```

## Versioning and releases
- The version lives in `Cargo.toml`; keep `Cargo.lock` and `CHANGELOG.md` in step (`scripts/check-version.sh` checks this in CI)
- Record user-visible changes under `## [Unreleased]` in `CHANGELOG.md`
- Branch from `prototype`; releases follow `BRANCHING.md` and the "Releasing" section of `README.md`

## Integration with endoreg_db
- Python wrapper reads `ENDOREG_REPORT_PDF_RENDERER_BIN`
- If not present in PATH, backend falls back to internal minimal PDF generation
- Keep failure messages concise; they may be surfaced in backend warnings
