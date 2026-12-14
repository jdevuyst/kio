#!/bin/sh
# Prove tool installation covers availability-driven checks without
# changing the implementation shard or installing absent, unselected extras.

set -eu

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/../../.." && pwd)
# Parse the real owner before the selection fixture substitutes its dispatch.
# shellcheck source=tools/toolchains/provision.sh disable=SC1091
. "${KIO_TEST_PROVISION_SOURCE:-$REPO_ROOT/tools/toolchains/provision.sh}"
scratch=$(mktemp -d)
# Match the physical store path used by the provisioner when TMPDIR is a symlink.
scratch=$(CDPATH='' cd -- "$scratch" && pwd -P)
trap 'rm -rf "$scratch"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

fixture="$scratch/repo with spaces"
bin="$scratch/bin with spaces"
mkdir -p "$fixture/ci" "$fixture/tools/toolchains" "$bin"
# Redirect only OS metadata to a fixture; all package selection/install code
# runs unchanged, while the mise shim prevents host package mutation.
sed "s@/etc/os-release@$scratch/os-release@g" "$REPO_ROOT/ci/impl-toolchain.sh" >"$fixture/ci/impl-toolchain.sh"
for utility in sh dirname awk tr cksum sed; do
  ln -s "$(command -v "$utility")" "$bin/$utility"
done

assert_equal() {
  if [ "$1" != "$2" ]; then
    printf 'impl-toolchain-selftest: %s: expected <%s>, got <%s>\n' "$3" "$2" "$1" >&2
    exit 1
  fi
}

select_tools() {
  tooling=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" tooling-impls "$expected")
}

for row in '2 go go go' '3 java javac java' '1 swift swiftc swift' '7 haskell ghc ghcup'; do
  # shellcheck disable=SC2086
  set -- $row
  seed=$1
  target=$2
  compiler=$3
  mise_tool=$4
  expected=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" select --extra-count=3 --seed="$seed-1-linux")
  case ",$expected," in
    *",kio@$target,"*) printf 'fixture seed includes %s\n' "$target" >&2; exit 1 ;;
  esac

  select_tools
  assert_equal "$tooling" "$expected" "$target absent tooling"

  printf '#!/bin/sh\nexit 96\n' >"$bin/$compiler"
  select_tools
  assert_equal "$tooling" "$expected" "$target nonexecutable tooling"

  # An executable shim may fail until its pinned tool is installed. Probe
  # command availability, not successful execution of the ambient version.
  chmod +x "$bin/$compiler"
  select_tools
  assert_equal "$tooling" "$expected,kio@$target" "$target present tooling"
  tools=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" extra-mise-tools "$tooling")
  if ! printf '%s\n' "$tools" | grep -qx "$mise_tool"; then
    printf 'impl-toolchain-selftest: missing pinned %s installation\n' "$mise_tool" >&2
    exit 1
  fi
  if [ "$target" = go ]; then
    cat >"$fixture/tools/toolchains/provision.sh" <<'EOF'
# Dispatch fixture only: language and dependency selection use the real owner.
toolchain_dispatch() {
  printf '%s|%s|%s\n' "$1" "$2" "$(toolchain_tool_names "$2")" >>"$KIO_TEST_MISE_LOG"
}
EOF
    core=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" core-impls)
    core_tools=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" tooling-impls "$core")
    PATH="$bin" KIO_TEST_MISE_LOG="$scratch/mise.log" \
      sh "$fixture/ci/impl-toolchain.sh" install "$core_tools" >"$scratch/install.log"
    installed_tools=$(sed -n '1p' "$scratch/mise.log")
    assert_equal "$installed_tools" 'toolchain-install|js,ts,python,rust,go|node npm:typescript python npm:pyright rust go' 'ambient Go uses the same exact owned selection as the core tools'
  fi
  if [ "$target" = java ]; then
    printf '%s\n' "$tools" | grep -qx maven || { printf 'missing pinned Maven installation\n' >&2; exit 1; }
    installed=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" installed-impls)
    assert_equal "$installed" '' 'javac alone is not a Java runtime implementation'
    cp "$bin/javac" "$bin/java"
    installed=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" installed-impls)
    assert_equal "$installed" '' 'Java without Maven is not a complete implementation'
    cp "$bin/javac" "$bin/mvn"
    installed=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" installed-impls)
    assert_equal "$installed" 'kio@java' 'Java and Maven make the implementation available'
    rm "$bin/java" "$bin/mvn"
  fi

  expected=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" impls)
  select_tools
  assert_equal "$tooling" "$expected" 'full tooling deduplicated'
  rm "$bin/$compiler"
done

cat >"$bin/uname" <<'EOF'
#!/bin/sh
printf '%s\n' "$KIO_TEST_UNAME"
EOF
cat >"$bin/mise" <<'EOF'
#!/bin/sh
printf '%s\n' "experimental=$MISE_EXPERIMENTAL $*" >>"$KIO_TEST_MISE_LOG"
EOF
chmod +x "$bin/uname" "$bin/mise"
for row in 'ubuntu 22.04 plain' 'ubuntu 24.04 t64' 'ubuntu 26.04 t64' 'debian 12 plain' 'debian 13 t64'; do
  # shellcheck disable=SC2086
  set -- $row
  printf 'ID=%s\nVERSION_ID=%s\n' "$1" "$2" >"$scratch/os-release"
  : >"$scratch/browser-mise.log"
  PATH="$bin" KIO_TEST_UNAME=Linux KIO_TEST_MISE_LOG="$scratch/browser-mise.log" \
    sh "$fixture/ci/impl-toolchain.sh" install-browser-system-packages --dry-run
  invocation=$(sed -n '1p' "$scratch/browser-mise.log")
  case "$3" in plain) suffix= ;; t64) suffix=t64 ;; esac
  for package in libasound2 libatk1.0-0 libglib2.0-0 libgtk-3-0; do
    case " $invocation " in
      *" apt:$package$suffix "*) ;;
      *) printf 'browser runtime: missing %s for %s %s\n' "$package$suffix" "$1" "$2" >&2; exit 1 ;;
    esac
  done
  case "$invocation" in
    'experimental=1 bootstrap packages apply --yes --update --dry-run '*) ;;
    *) printf 'browser runtime: not using the mise dry-run bootstrap: %s\n' "$invocation" >&2; exit 1 ;;
  esac
  for package in libdbus-glib-1-2 libxtst6 fonts-liberation; do
    case " $invocation " in
      *" apt:$package "*) ;;
      *) printf 'browser runtime: missing shared container/CI package %s\n' "$package" >&2; exit 1 ;;
    esac
  done
done
for platform in Darwin MINGW64_NT-10.0; do
  : >"$scratch/browser-mise.log"
  PATH="$bin" KIO_TEST_UNAME="$platform" KIO_TEST_MISE_LOG="$scratch/browser-mise.log" \
    sh "$fixture/ci/impl-toolchain.sh" install-browser-system-packages >"$scratch/browser-install.log"
  assert_equal "$(sed -n '1p' "$scratch/browser-mise.log")" '' "$platform has no browser OS package installer"
done
printf 'ID=unsupported\nVERSION_ID=1\n' >"$scratch/os-release"
if PATH="$bin" KIO_TEST_UNAME=Linux KIO_TEST_MISE_LOG="$scratch/browser-mise.log" \
  sh "$fixture/ci/impl-toolchain.sh" install-browser-system-packages >"$scratch/browser-error.log" 2>&1; then
  printf 'browser runtime: unsupported package route unexpectedly accepted\n' >&2
  exit 1
fi
assert_equal "$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" core-mise-tools | grep -cx http:kio-firefox)" 1 'same managed browser in the shared core tool list'

# Swift package use requires both the owned compiler and a runnable package manager.
for row in 'ubuntu 22.04 11' 'ubuntu 24.04 13' 'ubuntu 26.04 15'; do
  # shellcheck disable=SC2086
  set -- $row
  printf 'ID=%s\nVERSION_ID=%s\n' "$1" "$2" >"$scratch/os-release"
  packages=$(PATH="$bin" sh "$fixture/ci/impl-toolchain.sh" extra-system-packages kio@swift)
  printf '%s\n' "$packages" | grep -qx "apt:libgcc-$3-dev"
  printf '%s\n' "$packages" | grep -qx "apt:libstdc++-$3-dev"
done
swift_store=$scratch/swift-store
swift_bin=$swift_store/mise/data/installs/swift/6.4.0/bin
mkdir -p "$swift_bin"
cat >"$scratch/swift-mise" <<'EOF'
#!/bin/sh
case "$1" in
  where) printf '%s\n' "$KIO_TEST_SWIFT_INSTALL" ;;
  which) printf '%s/%s\n' "$KIO_TEST_SWIFT_INSTALL/bin" "$2" ;;
  *) exit 1 ;;
esac
EOF
cat >"$swift_bin/swiftc" <<'EOF'
#!/bin/sh
printf 'Swift version 6.4 (fixture)\n'
EOF
cp "$swift_bin/swiftc" "$swift_bin/swift"
cat >"$swift_bin/swift-package" <<'EOF'
#!/bin/sh
# SwiftPM 6.4 initializes a build directory when printing its full help.
if [ "$1" = --help ]; then mkdir -p .build; fi
exit "${KIO_TEST_SWIFT_PACKAGE_EXIT:-0}"
EOF
chmod +x "$scratch/swift-mise" "$swift_bin/swift" "$swift_bin/swiftc" "$swift_bin/swift-package"
export KIO_TEST_SWIFT_INSTALL="$swift_store/mise/data/installs/swift/6.4.0"
# The sourced toolchain code reads these variables and calls the fixture functions.
# shellcheck disable=SC2034,SC2317
verify_swift_fixture() (
  cd "$fixture"
  TC_ROOT=$swift_store TC_PLATFORM=linux-x64 TC_TOOLS=swift TC_PATH='' TC_MISE=$scratch/swift-mise
  toolchain_version() { printf '%s\n' 6.4.0; }
  toolchain_verify_selected
)
verify_swift_fixture >"$scratch/swift-verify.log" 2>&1 || { cat "$scratch/swift-verify.log" >&2; exit 1; }
if [ -e "$fixture/.build" ]; then
  printf 'Swift verifier created a build directory in the checkout\n' >&2
  exit 1
fi
if (KIO_TEST_SWIFT_PACKAGE_EXIT=127 verify_swift_fixture) >"$scratch/swift-package-error.log" 2>&1; then
  printf 'Swift verifier: broken package manager unexpectedly accepted\n' >&2
  exit 1
fi
grep -q 'Swift package manager is not runnable' "$scratch/swift-package-error.log"

witness_bin=$scratch/witness-bin
witness_work=$scratch/witness-work
owned_pyright=$scratch/store/mise/data/installs/npm-pyright/fixture
mkdir -p "$witness_bin" "$witness_work" "$owned_pyright/node_modules/.bin" "$owned_pyright/bin"
printf '%s\n' '#!/bin/sh' 'exit 0' >"$witness_bin/python3"
cp "$witness_bin/python3" "$witness_bin/python"
cat >"$witness_bin/mise" <<'EOF'
#!/bin/sh
printf '%s\n' "$KIO_TEST_SELECTED_PYRIGHT"
EOF
cat >"$owned_pyright/node_modules/.bin/pyright" <<'EOF'
#!/bin/sh
: >"$KIO_TEST_PYRIGHT_RAN"
EOF
cp "$owned_pyright/node_modules/.bin/pyright" "$owned_pyright/bin/pyright"
cp "$owned_pyright/node_modules/.bin/pyright" "$witness_bin/pyright"
chmod +x "$witness_bin/python3" "$witness_bin/python" "$witness_bin/mise" "$witness_bin/pyright" \
  "$owned_pyright/node_modules/.bin/pyright" "$owned_pyright/bin/pyright"
for layout in node_modules/.bin bin; do
  PATH="$owned_pyright/$layout:$witness_bin:$PATH" \
    KIO_TOOLCHAINS_ROOT="$scratch/store" \
    KIO_TEST_SELECTED_PYRIGHT="$owned_pyright/$layout/pyright" \
    KIO_TEST_PYRIGHT_RAN="$scratch/pyright-${layout##*/}-ran" \
    sh "$REPO_ROOT/ci/infra/toolchain-install-smoke.sh" --witness python "$witness_work"
  [ -e "$scratch/pyright-${layout##*/}-ran" ]
done
for selected in "$owned_pyright/node_modules/.bin/pyright" "$witness_bin/pyright"; do
  if PATH="$witness_bin:$PATH" KIO_TOOLCHAINS_ROOT="$scratch/store" \
    KIO_TEST_SELECTED_PYRIGHT="$selected" KIO_TEST_PYRIGHT_RAN="$scratch/ambient-pyright-ran" \
    sh "$REPO_ROOT/ci/infra/toolchain-install-smoke.sh" --witness python "$witness_work" \
    >"$scratch/pyright-error.log" 2>&1; then
    printf 'installer witness: ambient Pyright unexpectedly accepted\n' >&2
    exit 1
  fi
  grep -q 'error:.*Pyright' "$scratch/pyright-error.log"
done
[ ! -e "$scratch/ambient-pyright-ran" ]

# Exercise GHCup child verification without consulting an account installation.
ghcup_store="$scratch/ghcup-store"
ghc_bin="$ghcup_store/ghcup/.ghcup/ghc/9.10.3/bin"
cabal_bin="$ghcup_store/ghcup/cabal/3.16.1.0"
mkdir -p "$ghc_bin" "$ghcup_store/ghcup/.ghcup/ghc/9.10.3/lib" "$cabal_bin"
cat >"$ghc_bin/ghc" <<'EOF'
#!/bin/sh
case "$1" in
  --numeric-version) printf '%s\n' 9.10.3 ;;
  --print-libdir) printf '%s\n' "$KIO_TEST_GHC_LIBDIR" ;;
  *) exit 1 ;;
esac
EOF
printf '%s\n' '#!/bin/sh' 'exit 0' >"$ghc_bin/ghc-pkg"
cat >"$cabal_bin/cabal" <<'EOF'
#!/bin/sh
[ "$1" = --numeric-version ] || exit 1
printf '%s\n' "$KIO_TEST_CABAL_VERSION"
EOF
chmod +x "$ghc_bin/ghc" "$ghc_bin/ghc-pkg" "$cabal_bin/cabal"
export KIO_TEST_GHC_LIBDIR="$ghcup_store/ghcup/.ghcup/ghc/9.10.3/lib"
export KIO_TEST_CABAL_VERSION=3.16.1.0
# The sourced toolchain code reads these variables and calls the fixture functions.
# shellcheck disable=SC2034,SC2317
verify_ghcup_fixture() (
  # shellcheck disable=SC2030,SC2031 # Fixture state intentionally stays in this subshell.
  TC_ROOT=$ghcup_store TC_PLATFORM=linux-x64 TC_PATH='' TC_ENVIRONMENT=development
  # shellcheck source=tools/toolchains/ghcup.sh disable=SC1091
  . "$REPO_ROOT/tools/toolchains/ghcup.sh"
  toolchain_ghcup_version() { tc_ghc=9.10.3; tc_cabal=3.16.1.0; }
  toolchain_ghcup_verify
  [ "$TC_PATH" = "$cabal_bin:$ghc_bin" ]
)
verify_ghcup_fixture >"$scratch/ghcup-verify.log" 2>&1
KIO_TEST_CABAL_VERSION=0.0.0
export KIO_TEST_CABAL_VERSION
if verify_ghcup_fixture >"$scratch/ghcup-version-error.log" 2>&1; then
  printf 'GHCup verifier: mismatched cabal-install version accepted\n' >&2
  exit 1
fi
grep -q 'cabal-install version mismatch' "$scratch/ghcup-version-error.log"
KIO_TEST_CABAL_VERSION=3.16.1.0
export KIO_TEST_CABAL_VERSION
mv "$cabal_bin/cabal" "$scratch/ambient-cabal"
ln -s "$scratch/ambient-cabal" "$cabal_bin/cabal"
if verify_ghcup_fixture >"$scratch/ghcup-origin-error.log" 2>&1; then
  printf 'GHCup verifier: external cabal-install accepted\n' >&2
  exit 1
fi
grep -q 'cabal-install escaped its exact installation' "$scratch/ghcup-origin-error.log"

# A partial or invalid isolate is replaced only after its staged replacement
# has been installed and verified; a failed attempt remains retryable.
cat >"$scratch/fake-ghcup" <<'EOF'
#!/bin/sh
case " $* " in *' install ghc '*) exit 0 ;; esac
while [ "$#" -gt 0 ]; do
  if [ "$1" = --isolate ]; then shift; destination=$1; break; fi
  shift
done
mkdir -p "$destination"
[ "${KIO_TEST_CABAL_INSTALL_FAIL:-0}" = 0 ] || exit 1
printf '#!/bin/sh\nprintf "%%s\\n" "%s"\n' "$KIO_TEST_CABAL_INSTALL_VERSION" >"$destination/cabal"
chmod +x "$destination/cabal"
EOF
cat >"$scratch/fake-mise" <<'EOF'
#!/bin/sh
printf '%s\n' "$KIO_TEST_GHCUP_MANAGER"
EOF
chmod +x "$scratch/fake-ghcup" "$scratch/fake-mise"
export KIO_TEST_GHCUP_MANAGER="$scratch/fake-ghcup"
export KIO_TEST_CABAL_INSTALL_VERSION=3.16.1.0
mkdir -p "$ghcup_store/downloads"
printf 'fixture\n' >"$ghcup_store/downloads/ghcup-fixture.yaml"
# The sourced toolchain code reads these variables and calls the fixture functions.
# shellcheck disable=SC2034,SC2317
install_ghcup_fixture() (
  TC_ROOT=$ghcup_store TC_PLATFORM=linux-x64 TC_ENVIRONMENT=development TC_MISE=$scratch/fake-mise
  # shellcheck source=tools/toolchains/ghcup.sh disable=SC1091
  . "$REPO_ROOT/tools/toolchains/ghcup.sh"
  toolchain_ghcup_version() { tc_ghc=9.10.3; tc_cabal=3.16.1.0; }
  toolchain_scalar() { case "$1" in metadata.url) printf '%s\n' unused ;; metadata.sha256) printf '%s\n' fixture ;; esac; }
  toolchain_hash() { printf '%s\n' fixture; }
  toolchain_version() { printf '%s\n' fixture; }
  toolchain_ghcup_install
)
rm "$cabal_bin/cabal"
: >"$cabal_bin/partial"
if (KIO_TEST_CABAL_INSTALL_FAIL=1 install_ghcup_fixture) >"$scratch/ghcup-stage-error.log" 2>&1; then
  printf 'GHCup installer: failed staging unexpectedly accepted\n' >&2
  exit 1
fi
[ -f "$cabal_bin/partial" ]
install_ghcup_fixture >"$scratch/ghcup-stage-retry.log" 2>&1
verify_ghcup_fixture >"$scratch/ghcup-stage-verify.log" 2>&1
[ ! -e "$cabal_bin/partial" ]
KIO_TEST_CABAL_INSTALL_VERSION=0.0.0
export KIO_TEST_CABAL_INSTALL_VERSION
printf '%s\n' '#!/bin/sh' 'printf "0.0.0\\n"' >"$cabal_bin/cabal"
if install_ghcup_fixture >"$scratch/ghcup-bad-stage.log" 2>&1; then
  printf 'GHCup installer: wrong staged version unexpectedly accepted\n' >&2
  exit 1
fi
[ "$("$cabal_bin/cabal" --numeric-version)" = 0.0.0 ]
KIO_TEST_CABAL_INSTALL_VERSION=3.16.1.0
export KIO_TEST_CABAL_INSTALL_VERSION
install_ghcup_fixture >"$scratch/ghcup-repair.log" 2>&1
verify_ghcup_fixture >"$scratch/ghcup-repair-verify.log" 2>&1

printf 'impl-toolchain-selftest: pass (host selection; browser packages; Pyright and GHCup ownership)\n'
