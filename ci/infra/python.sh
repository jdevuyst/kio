# shellcheck shell=sh disable=SC2034
# Match the Python executable provided by the project toolchain.
case "${OS:-}:${MSYSTEM:-}" in
  Windows_NT:*|*:MINGW*|*:MSYS*|*:CYGWIN*) CI_PYTHON=python ;;
  *) CI_PYTHON=python3 ;;
esac
