# shellcheck shell=sh
# Resolve the selected executable before the per-case check enters its copy.
resolve_typed_checker() (
  checker_dir=$1
  checker_name=$2
  # The command runs inside npm's project-local executable environment.
  # shellcheck disable=SC2016
  checker_probe='command -v "$KIO_TYPED_CHECKER"'
  if [ -n "${KIO_TOOLCHAIN_ENVIRONMENT:-}" ]; then
    selected=$(command -v "$checker_name") || return 1
  elif command -v mise >/dev/null 2>&1 &&
     selected=$(cd "$checker_dir" && mise which "$checker_name" 2>/dev/null) &&
     [ -n "$selected" ]; then
    :
  elif selected=$(command -v "$checker_name") && [ -n "$selected" ]; then
    :
  elif command -v npx >/dev/null 2>&1 &&
     selected=$(KIO_TYPED_CHECKER="$checker_name" npx --offline --no-install \
       -c "$checker_probe" 2>/dev/null) &&
     [ -n "$selected" ]; then
    :
  else
    return 1
  fi
  case "$selected" in
    /*|[A-Za-z]:[\\/]*) ;;
    *) selected=$PWD/$selected ;;
  esac
  printf '%s\n' "$selected"
)
