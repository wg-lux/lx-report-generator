# Build, test and manually publish the lx-report-generator distributions.
#
#   make dist      build the portable Linux x86-64 wheel and the sdist
#   make smoke     install the wheel in a clean container and render a PDF
#   make check     validate the package metadata
#   make release   all of the above
#   make publish   test everything again, then upload to PyPI
#
# The wheel is built in a manylinux2014 container. A wheel built directly on
# NixOS links to /nix/store and does not run on other machines.

SHELL := bash
.SHELLFLAGS := -euo pipefail -c
.DEFAULT_GOAL := help

ENGINE ?= $(shell command -v podman || command -v docker)
# A development shell's library path can stop the container engine from starting.
RUN := env -u LD_LIBRARY_PATH $(ENGINE) run --rm --platform linux/amd64
TWINE ?= uvx --from 'twine>=6.1,<6.2' twine
REPOSITORY ?= pypi

MATURIN_IMAGE := ghcr.io/pyo3/maturin:v1.15.0@sha256:1c897d72a79c083cdea8829662f7b28e7657cf5b0d7f44fb4231e55998cf52ed
PYTHON_IMAGE := docker.io/library/python:3.12-slim-bookworm@sha256:44cf1793efa7c7a476bb0f2cff81443f4a072c90c1cb127e2924933daa3e8c64

VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
WHEEL := dist/lx_report_generator-$(VERSION)-py3-none-manylinux_2_17_x86_64.manylinux2014_x86_64.whl
SDIST := dist/lx_report_generator-$(VERSION).tar.gz

.PHONY: help dist smoke check release publish

help:
	@sed -n '3,7p' Makefile | sed 's/^# *//'

dist:
	mkdir -p dist
	$(RUN) \
		-v "$(CURDIR):/io:ro" -v "$(CURDIR)/dist:/out" -w /io \
		--entrypoint bash "$(MATURIN_IMAGE)" -euo pipefail -c '\
			maturin build --release --locked --compatibility manylinux2014 \
				--target-dir /tmp/target --out /out; \
			maturin sdist --out /out'
	test -f "$(WHEEL)"
	test -f "$(SDIST)"

smoke:
	$(RUN) --network none \
		-v "$(CURDIR)/dist:/dist:ro" -v "$(CURDIR)/examples:/examples:ro" -w /tmp \
		"$(PYTHON_IMAGE)" sh -euc '\
			pip install --quiet --root-user-action=ignore --no-index "/$(WHEEL)"; \
			report_pdf_renderer --input /examples/report_payload.json --output report.pdf; \
			head -c 5 report.pdf | grep -q "%PDF-"'
	@echo "smoke passed: $(WHEEL)"

check:
	$(TWINE) check --strict "$(WHEEL)" "$(SDIST)"

release:
	$(MAKE) dist
	$(MAKE) smoke
	$(MAKE) check

publish:
	$(MAKE) smoke
	$(MAKE) check
	$(TWINE) upload --repository "$(REPOSITORY)" "$(WHEEL)" "$(SDIST)"
