# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/). The version is set in `Cargo.toml`.

## [Unreleased]

## [0.1.3] - 2026-12-17

### Added

- An MIT `LICENSE` file. Wheels and the sdist now include the license text.

### Changed

- Updated `anyhow`, `clap`, `serde` and `serde_json` to their latest patch and
  minor versions.
- Workflow actions moved to their current major versions
  (`actions/checkout` v7, `actions/upload-artifact` v7,
  `actions/download-artifact` v8, `actions/setup-python` v7).
- Dependabot updates now target `prototype`. `image` stays on 0.24, the
  version that `printpdf` 0.7 uses.

## [0.1.2] - 2026-12-17

### Fixed

- Layout values that are not finite, exceed the PDF page limit of 5080 mm, or
  leave no room between the margins are now rejected with an error. Before,
  very large values became infinite page sizes and produced an invalid PDF.
- Image, grid cell and spacer sizes outside the page are ignored with a warning
  on stderr, and the default size is used.
- A wrapped image caption now stays on the same page as its image.
- Grid captions are shortened to fit their cell instead of overlapping the
  neighbouring cells.
- An image grid row always fits the page width. A `cell_width_mm` that would
  make the row overflow is ignored with a warning.

### Security

- The placeholder for an image that cannot be loaded names only the file. The
  full path and the OS error go to stderr instead of into the PDF.
- Release workflow actions are pinned to commit SHAs. Manual TestPyPI releases
  must run from `main`, `prototype` or `release/*`, and PyPI releases must be
  tagged on `main`.

### Added

- Unit tests for layout validation, captions and missing images.
- CI checks that `Cargo.lock` and this changelog match the version in
  `Cargo.toml`.
- Tagged releases create a GitHub release with the changelog notes and the
  built distributions.
- Dependabot updates for workflow actions and Cargo dependencies.

## [0.1.1] - 2026-12-15

### Changed

- The Python package is now called `lx-report-generator`. The program it
  installs is still `report_pdf_renderer`.

### Added

- Wheels for Linux (glibc and musl), macOS and Windows, built with Maturin.
- CI, release and branch policy workflows.

### Fixed

- Errors while writing the PDF to disk are reported instead of ignored.
- Layout values are kept as `f64` and converted only at the PDF boundary.

## [0.1.0] - 2026-05-15

First release, published as `report-pdf-renderer`.

[Unreleased]: https://github.com/wg-lux/lx-report-generator/compare/v0.1.3...HEAD
[0.1.3]: https://github.com/wg-lux/lx-report-generator/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/wg-lux/lx-report-generator/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/wg-lux/lx-report-generator/releases/tag/v0.1.1
[0.1.0]: https://pypi.org/project/report-pdf-renderer/0.1.0/
