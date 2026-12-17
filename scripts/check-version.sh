#!/usr/bin/env bash
# Checks that the package version is consistent across the repository.
#
#   scripts/check-version.sh            check Cargo.toml, Cargo.lock, CHANGELOG.md
#   scripts/check-version.sh v1.2.3     also check that the tag matches
#
# Prints the version on success.
set -euo pipefail

cd "$(dirname "$0")/.."

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
name="$(sed -n 's/^name = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"

fail() {
    echo "error: $*" >&2
    exit 1
}

[[ "${version}" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] ||
    fail "Cargo.toml version '${version}' is not a release version (X.Y.Z)"

lock_version="$(awk -v n="${name}" '
    $0 == "name = \"" n "\"" { found = 1; next }
    found && /^version = / { gsub(/"/, "", $3); print $3; exit }
' Cargo.lock)"
[[ "${lock_version}" == "${version}" ]] ||
    fail "Cargo.lock has ${name} ${lock_version:-<missing>}, Cargo.toml has ${version}; run 'cargo update -p ${name}'"

grep -Eq "^## \[${version//./\\.}\]" CHANGELOG.md ||
    fail "CHANGELOG.md has no '## [${version}]' section"

if [[ $# -gt 0 ]]; then
    [[ "${1#v}" == "${version}" ]] ||
        fail "tag $1 does not match Cargo.toml version ${version}"
fi

echo "${version}"
