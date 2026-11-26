#!/bin/sh
# Delegated GHC and cabal-install from a verified upstream metadata snapshot.

toolchain_ghcup_version() {
  tc_ghc=$(toolchain_scalar "ghc.$TC_ENVIRONMENT.version" "$REPO_ROOT/tools/toolchains/ghcup.toml" 2>/dev/null || \
    toolchain_scalar ghc.development.version "$REPO_ROOT/tools/toolchains/ghcup.toml")
  tc_cabal=$(toolchain_scalar "cabal.$TC_ENVIRONMENT.version" "$REPO_ROOT/tools/toolchains/ghcup.toml" 2>/dev/null || \
    toolchain_scalar cabal.development.version "$REPO_ROOT/tools/toolchains/ghcup.toml")
}

toolchain_ghcup_install() {
  toolchain_ghcup_version
  tc_url=$(toolchain_scalar metadata.url "$REPO_ROOT/tools/toolchains/ghcup.toml")
  tc_hash=$(toolchain_scalar metadata.sha256 "$REPO_ROOT/tools/toolchains/ghcup.toml")
  mkdir -p "$TC_ROOT/downloads"
  tc_metadata="$TC_ROOT/downloads/ghcup-$tc_hash.yaml"
  if [ ! -f "$tc_metadata" ] || [ "$(toolchain_hash "$tc_metadata")" != "$tc_hash" ]; then
    curl --fail --location --silent --show-error --retry 2 "$tc_url" >"$tc_metadata.partial"
    [ "$(toolchain_hash "$tc_metadata.partial")" = "$tc_hash" ] || toolchain_fail 'GHCup metadata checksum mismatch'
    mv "$tc_metadata.partial" "$tc_metadata"
  fi
  tc_manager=$("$TC_MISE" which ghcup --tool "ghcup@$(toolchain_version ghcup)")
  "$tc_manager" --url-source "file://$tc_metadata" --metadata-fetching-mode Strict --cache \
    install ghc "$tc_ghc" --no-set >&2
  tc_cabal_bin="$TC_ROOT/ghcup/cabal/$tc_cabal"
  tc_cabal_exe="$tc_cabal_bin/cabal"
  case "$TC_PLATFORM" in windows-*) tc_cabal_exe=$tc_cabal_exe.exe ;; esac
  if [ ! -x "$tc_cabal_exe" ] ||
      [ "$(toolchain_real_path "$tc_cabal_exe")" != "$tc_cabal_exe" ] ||
      [ "$("$tc_cabal_exe" --numeric-version 2>/dev/null)" != "$tc_cabal" ]; then
    mkdir -p "$TC_ROOT/ghcup/cabal"
    tc_cabal_stage=$(mktemp -d "$TC_ROOT/ghcup/cabal/.install.XXXXXX")
    tc_staged_bin="$tc_cabal_stage/bin"
    tc_staged_exe="$tc_staged_bin/cabal"
    case "$TC_PLATFORM" in windows-*) tc_staged_exe=$tc_staged_exe.exe ;; esac
    if ! "$tc_manager" --url-source "file://$tc_metadata" --metadata-fetching-mode Strict --cache \
        install cabal "$tc_cabal" --isolate "$tc_staged_bin" >&2 ||
        [ ! -x "$tc_staged_exe" ] ||
        [ "$(toolchain_real_path "$tc_staged_exe")" != "$tc_staged_exe" ] ||
        [ "$("$tc_staged_exe" --numeric-version 2>/dev/null)" != "$tc_cabal" ]; then
      rm -rf "$tc_cabal_stage"
      toolchain_fail 'cabal-install staging failed verification'
    fi
    if [ -e "$tc_cabal_bin" ] || [ -L "$tc_cabal_bin" ]; then
      mv "$tc_cabal_bin" "$tc_cabal_stage/previous"
    fi
    if ! mv "$tc_staged_bin" "$tc_cabal_bin"; then
      if [ -e "$tc_cabal_stage/previous" ] || [ -L "$tc_cabal_stage/previous" ]; then
        mv "$tc_cabal_stage/previous" "$tc_cabal_bin"
      fi
      rm -rf "$tc_cabal_stage"
      toolchain_fail 'cabal-install publication failed'
    fi
    rm -rf "$tc_cabal_stage"
  fi
}

toolchain_ghcup_verify() {
  toolchain_ghcup_version
  tc_ghc_bin="$TC_ROOT/ghcup/.ghcup/ghc/$tc_ghc/bin"
  case "$TC_PLATFORM" in windows-*) tc_ghc_bin="$TC_ROOT/ghcup/ghcup/ghc/$tc_ghc/bin" ;; esac
  [ -x "$tc_ghc_bin/ghc" ] || [ -x "$tc_ghc_bin/ghc.exe" ] || toolchain_fail "GHC $tc_ghc is missing"
  tc_ghc_exe="$tc_ghc_bin/ghc"
  case "$TC_PLATFORM" in windows-*) tc_ghc_exe=$tc_ghc_exe.exe ;; esac
  tc_ghc_real=$(toolchain_real_path "$tc_ghc_exe")
  case "$tc_ghc_real" in "${tc_ghc_bin%/bin}/"*) ;; *) toolchain_fail 'GHC escaped its exact installation' ;; esac
  tc_observed=$("$tc_ghc_bin/ghc" --numeric-version)
  [ "$tc_observed" = "$tc_ghc" ] || toolchain_fail 'GHC version mismatch'
  tc_ghc_libdir=$(toolchain_native_path "$("$tc_ghc_bin/ghc" --print-libdir)")
  tc_ghc_libdir=$(CDPATH='' cd -- "$tc_ghc_libdir" && pwd -P)
  tc_ghc_libdir=$(toolchain_native_path "$tc_ghc_libdir")
  case "$tc_ghc_libdir" in "${tc_ghc_bin%/bin}/"*) ;; *) toolchain_fail 'GHC library directory escaped its exact installation' ;; esac
  tc_cabal_bin="$TC_ROOT/ghcup/cabal/$tc_cabal"
  tc_cabal_exe="$tc_cabal_bin/cabal"
  case "$TC_PLATFORM" in windows-*) tc_cabal_exe=$tc_cabal_exe.exe ;; esac
  [ -x "$tc_cabal_exe" ] || toolchain_fail "cabal-install $tc_cabal is missing"
  tc_cabal_real=$(toolchain_real_path "$tc_cabal_exe")
  [ "$tc_cabal_real" = "$tc_cabal_exe" ] || toolchain_fail 'cabal-install escaped its exact installation'
  tc_cabal_observed=$("$tc_cabal_exe" --numeric-version)
  [ "$tc_cabal_observed" = "$tc_cabal" ] || toolchain_fail 'cabal-install version mismatch'
  TC_PATH="$(toolchain_shell_path "$tc_cabal_bin"):$(toolchain_shell_path "$tc_ghc_bin")${TC_PATH:+:$TC_PATH}"
  printf 'toolchain: cabal-install %s %s\n' "$tc_cabal" "$tc_cabal_exe" >&2
  printf 'toolchain-verified: cabal-install observed=%s\n' "$tc_cabal_observed" >&2
  printf 'toolchain: ghc %s %s\n' "$tc_ghc" "$tc_ghc_bin/ghc" >&2
  printf 'toolchain-verified: ghc observed=%s\n' "$tc_observed" >&2
  "$tc_ghc_bin/ghc-pkg" field base version >&2
  "$tc_ghc_bin/ghc-pkg" field text version >&2
}
